use ft_shot_core::wire::{body_len, handshake, FromHelper, ToHelper};
use std::io::{self, Read, Write};

// Fixed in advance so neither crash path needs the allocator or a lock.
pub const CRASH_FRAME: &[u8] = b"\x13\0\0\0{\"type\":\"crashing\"}";

pub fn receive(input: &mut impl Read) -> io::Result<ToHelper> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let len = body_len(&header).map_err(|_| io::ErrorKind::InvalidData)?;
    let mut frame = vec![0; 4 + len];
    frame[..4].copy_from_slice(&header);
    input.read_exact(&mut frame[4..])?;
    ToHelper::decode(&frame).map_err(|_| io::ErrorKind::InvalidData.into())
}

pub fn send(output: &mut impl Write, msg: FromHelper) -> io::Result<()> {
    let bytes = msg.encode().map_err(|_| io::ErrorKind::InvalidData)?;
    output.write_all(&bytes)
}

pub fn greet(input: &mut impl Read, output: &mut impl Write) -> io::Result<bool> {
    let ToHelper::Hello { version } = receive(input)? else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let reply = handshake(version);
    let ready = matches!(reply, FromHelper::Ready {});
    send(output, reply)?;
    Ok(ready)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::wire::{MAX_JSON, VERSION};

    #[test]
    fn handshake_consumes_one_frame_and_rejects_mismatch() {
        for (version, ready, reply) in [
            (VERSION, true, FromHelper::Ready {}),
            (VERSION + 1, false, FromHelper::Mismatch {}),
        ] {
            let mut bytes = ToHelper::Hello { version }.encode().unwrap();
            bytes.extend(ToHelper::Ping {}.encode().unwrap());
            let mut input = bytes.as_slice();
            let mut output = Vec::new();
            assert_eq!(greet(&mut input, &mut output).unwrap(), ready);
            assert_eq!(FromHelper::decode(&output), Ok(reply));
            assert_eq!(receive(&mut input).unwrap(), ToHelper::Ping {});
            assert_eq!(
                receive(&mut input).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
    }

    #[test]
    fn rejects_first_ping_partial_input_and_oversize_before_reading_body() {
        let ping = ToHelper::Ping {}.encode().unwrap();
        let mut output = Vec::new();
        assert!(greet(&mut ping.as_slice(), &mut output).is_err());
        assert!(output.is_empty());
        for end in 0..ping.len() {
            assert_eq!(
                receive(&mut &ping[..end]).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
        }
        let header = (MAX_JSON as u32 + 1).to_le_bytes();
        assert_eq!(
            receive(&mut header.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn crash_report_has_no_payload() {
        assert_eq!(CRASH_FRAME, FromHelper::Crashing {}.encode().unwrap());
        assert_eq!(&CRASH_FRAME[4..], br#"{"type":"crashing"}"#);
    }
}
