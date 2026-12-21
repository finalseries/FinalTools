use super::redaction::{sample, H, W};
use super::*;
use crate::output::{copy, Error, Image};
use ft_shot_core::{notice::SaveError, settings::Format};

// The save encoder is private to output. Compile that same source against
// a memory sink so the tests need neither file access nor a wider save API.
mod encode {
    include!("../../output/encode.rs");
}

// Supply the encoder's enclosing error adapter for its own disk-full test.
fn failure(e: &std::io::Error, fallback: SaveError) -> Error {
    Error::Failed(if e.kind() == std::io::ErrorKind::StorageFull {
        SaveError::DiskFull
    } else {
        fallback
    })
}

fn write_error(e: std::io::Error) -> Error {
    failure(&e, SaveError::Write)
}

fn drag(session: &mut AnnotateSession, tool: Tool, start: LocalPoint, end: LocalPoint) {
    if session.selected_tool() != Some(tool) {
        session.select_tool(tool);
    }
    session.pointer_down(start, (W as u32, H as u32), false);
    session.pointer_up(end, false);
}

fn replay(base: &[u8], session: &AnnotateSession) -> Vec<u8> {
    compose(
        W as u32,
        H as u32,
        base,
        session.active_marks(),
        None,
        &Font,
    )
    .unwrap()
}

fn history(n: usize) -> AnnotateSession {
    let mut session = AnnotateSession::default();
    for i in 0..n {
        let (x, y) = ((i * 23 % 250) as i32, (i * 17 % 120) as i32);
        let tool = match i % 20 {
            0 => Tool::Text,
            1 => Tool::Line,
            2 => Tool::Mosaic,
            3 => Tool::Blur,
            4 => Tool::Number,
            5 => Tool::Ellipse,
            6 => Tool::Arrow,
            7 => Tool::Freehand,
            _ => Tool::Rect,
        };
        drag(&mut session, tool, p(x, y), p(x + 90, y + 60));
        if tool == Tool::Text {
            session.insert_text("AB\nCD");
            assert!(session.commit_text_edit());
        }
    }
    assert_eq!(session.active_count(), n);
    session
}

#[test]
fn session_replays_five_and_two_hundred_marks_bit_for_bit() {
    let base = sample();
    for (n, steps) in [(5, 5), (200, 100)] {
        let mut session = history(n);
        let before = replay(&base, &session);
        let mut cached = base.clone();
        for mark in session.active_marks() {
            apply_mark(W as u32, H as u32, &mut cached, mark, &Font).unwrap();
        }
        assert!(before == cached && before != base);
        for _ in 0..steps {
            assert!(session.undo());
        }
        let undone = replay(&base, &session);
        assert!(undone != before);
        if n == steps {
            assert!(undone == base);
        }
        for _ in 0..steps {
            assert!(session.redo());
        }
        let after = replay(&base, &session);
        assert!(after == before);
        verify_outputs(&after);
    }
}

fn verify_outputs(buf: &[u8]) {
    let image = Image {
        width: W as u32,
        height: H as u32,
        bgra: buf,
    };
    let progress = copy::prepare(&image).unwrap().poll(0, |dib| {
        assert!(&dib.as_bytes()[124..] == buf);
        copy::Attempt::Committed
    });
    assert!(matches!(progress, copy::Progress::Finished(Notice::Copied)));

    let bytes = |format| {
        let mut data = Vec::new();
        encode::prepare(&image, format, 90)
            .unwrap()
            .write(&mut data)
            .unwrap();
        data
    };
    let png = bytes(Format::Png);
    let decoded = image::load_from_memory(&png).unwrap().into_rgba8();
    assert_eq!(decoded.dimensions(), (image.width, image.height));
    for (pixel, &[b, g, r, a]) in decoded.pixels().zip(buf.as_chunks::<4>().0) {
        assert_eq!(pixel.0, [r, g, b, a]);
    }
    let mut rest = &png[8..];
    loop {
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let kind = &rest[4..8];
        assert!(matches!(kind, b"IHDR" | b"IDAT" | b"IEND"));
        rest = &rest[12 + len..];
        if kind == b"IEND" {
            assert!(rest.is_empty());
            break;
        }
    }

    let jpeg = bytes(Format::Jpeg);
    assert_eq!(
        image::load_from_memory(&jpeg)
            .unwrap()
            .into_rgb8()
            .dimensions(),
        decoded.dimensions()
    );
    let mut rest = jpeg.strip_prefix(&[255, 216]).unwrap();
    // The codec emits one fixed APP0 JFIF identifier without a thumbnail.
    // Reject extra APP segments, comments, additional scans and trailing bytes.
    assert_eq!(&rest[..9], b"\xff\xe0\x00\x10JFIF\0");
    assert_eq!(&rest[16..18], &[0, 0]);
    rest = &rest[18..];
    loop {
        assert_eq!(rest[0], 255);
        let marker = rest[1];
        let len = u16::from_be_bytes([rest[2], rest[3]]) as usize;
        rest = &rest[2 + len..];
        if marker == 0xda {
            let scan = rest.strip_suffix(&[255, 217]).unwrap();
            assert!(scan.windows(2).all(|pair| pair[0] != 255 || pair[1] == 0));
            break;
        }
        assert!(matches!(marker, 0xc0 | 0xc4 | 0xdb));
    }
}

#[test]
fn exports_only_flattened_pixels_across_undo_redo() {
    let base = sample();
    for tool in [Tool::Blur, Tool::Mosaic] {
        let mut session = AnnotateSession::default();
        drag(&mut session, tool, p(0, 0), p(W as i32, H as i32));
        let masked = replay(&base, &session);
        assert!(masked != base);
        verify_outputs(&masked);
        drag(&mut session, Tool::Line, p(0, 24), p(351, 24));
        let mut expected = masked.clone();
        for y in 21..27 {
            expected.as_chunks_mut::<4>().0[y * W..(y + 1) * W].fill(RED);
        }
        let painted = replay(&base, &session);
        assert!(painted == expected);
        verify_outputs(&painted);
        assert!(session.undo());
        let undone = replay(&base, &session);
        assert!(undone == masked);
        verify_outputs(&undone);
        assert!(session.redo());
        let redone = replay(&base, &session);
        assert!(redone == expected);
        verify_outputs(&redone);
    }
}

#[test]
#[ignore = "manual release timing, no machine-dependent threshold"]
fn measure_replay_and_preview() {
    use std::{hint::black_box, time::Instant};
    let session = history(200);
    let base = WHITE.repeat(2560 * 1440);
    let mut preview = base.clone();
    let run = || compose(2560, 1440, &base, session.active_marks(), None, &Font).unwrap();
    let cached = run();
    let mut replay_times = Vec::new();
    let mut preview_times = Vec::new();
    for _ in 0..11 {
        let start = Instant::now();
        black_box(run());
        replay_times.push(start.elapsed());
        let start = Instant::now();
        preview.copy_from_slice(&cached);
        apply_mark(2560, 1440, &mut preview, &session.active_marks()[3], &Font).unwrap();
        black_box(&preview);
        preview_times.push(start.elapsed());
    }
    replay_times.sort_unstable();
    preview_times.sort_unstable();
    println!(
        "median of 11: 200 marks {:?}, copy and blur {:?}",
        replay_times[5], preview_times[5]
    );
}
