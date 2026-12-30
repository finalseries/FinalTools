//! What the installer says of 搜索文件 (14's REQ-1408 and REQ-1433), in its own window ([`super::setup_ui`]) and in the pages
//! of Setup ([`super::setup::setup_files`]): the names, the recommendation and the memory are those of the settings page,
//! the notes are shorter.

use ft_common::lang::{sentences, Text};
use ft_common::{tr, trf};
use ft_files_core::tier::Tier;
use ft_files_core::wire::Computer;
use ft_launcher_core::settings::FileRange;

use crate::centre::files::text;

pub const ABOUT: Text = Text::new("在输入窗直接打字，就能找到这台电脑上的文件和文件夹。只搜索名称，不读取内容；名称保存在这台电脑的索引里，不会上传。", "Type in the launcher to find the files and folders on this PC. Only names are searched, not what is in the files. The names are kept in an index on this PC and are not uploaded.");
pub const LATER: Text = Text::new("以后可以在「设置 › 搜索文件」里更改。", "You can change this later in Settings › File Search.");

pub const PREVIEW: Text = Text::new("文件预览", "File Preview");
pub const PREVIEW_TEXT: Text = Text::new("在结果旁边显示选中文件的内容，只读取这一个文件，不会上传。这是一个扩展，FinalTools 启动后下载，以后可以移除。", "This extension shows the selected file beside the results. It reads only that file and uploads nothing. It’s downloaded after FinalTools opens, and you can remove it later.");

fn recommended(name: &str, is: bool) -> String {
    if is { trf!("{name}（{}）", "{name} ({})", text::RECOMMENDED.s().to_lowercase()) } else { name.to_string() }
}

/// 所有文件 is the one recommended on every computer.
pub fn range(r: FileRange) -> String {
    recommended(text::range(r), r == FileRange::All)
}

pub fn range_note(r: FileRange) -> &'static str {
    match r {
        FileRange::All => tr!("整个硬盘。系统和临时文件排在结果的最后，不会挤掉常用的文件。适合想找到任何文件的人。", "The whole drive. System and temporary files come last in the results, so they don’t push out the files you use. For finding any file at all."),
        FileRange::Usual => tr!("整个硬盘，但跳过系统文件、临时文件，以及开发工具自动生成的文件夹。适合不想看到这些文件的人。", "The whole drive, except system files, temporary files and the folders that development tools make by themselves. For those who don’t want to see these files."),
        FileRange::Personal => tr!("桌面、文档、下载、图片、音乐、视频和 OneDrive。放在其他位置的文件搜不到。", "Desktop, Documents, Downloads, Pictures, Music, Videos and OneDrive. Files in other places aren’t found."),
        FileRange::Off | FileRange::Unasked => text::range_note(FileRange::Off),
    }
}

pub fn tier(t: Tier, best: bool) -> String {
    recommended(text::tier(t), best)
}

/// What the tier takes with that range, and what it is like.
pub fn tier_note(t: Tier, r: FileRange, c: &Computer) -> String {
    let takes = match c.names {
        // How many files the personal folders have is not known before they are read.
        _ if r == FileRange::Personal => tr!("个人文件夹的文件比整个硬盘少得多，占用的内存也少得多。", "Personal folders have far fewer files than the whole drive, so this takes far less memory.").to_string(),
        Some(n) => {
            let most = text::mb(t.most(n));
            trf!("最多约用 {most} 内存。", "Takes at most about {most} of memory.")
        }
        None => tr!("文件越多，占用的内存越多。", "The more files, the more memory it takes.").to_string(),
    };
    let like = match t {
        Tier::Plain => tr!("最快，占用内存最多。适合内存充足的电脑。", "Fastest, and takes the most memory. For PCs with plenty of it."),
        Tier::Packed => tr!("速度和「极速」几乎一样，占用的内存较少。适合大多数电脑。", "Almost as fast as “Fastest”, with less memory. For most PCs."),
        Tier::Drive => tr!("占用内存最少，每次搜索都要读硬盘，结果会晚一点出现。适合内存小的电脑。", "Takes the least memory. Every search reads the drive, so results come a little later. For PCs with little memory."),
    };
    let slow = if t == Tier::Drive && c.hard_disk { text::SLOW.s() } else { "" };
    sentences([takes.as_str(), like, slow])
}

/// Why that tier is recommended here, and that nothing is final.
pub fn why(c: &Computer) -> String {
    sentences([text::tier_why(c).as_str(), LATER.s()])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with, Lang};

    const GB: u64 = 1 << 30;

    /// Setup's own pages have these from its script.
    #[test]
    fn the_installers_pages_say_the_same() {
        let iss = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/FinalTools.iss")).expect("the installer script");
        for (name, says) in [("FilesCaption", text::TITLE), ("FilesText", ABOUT), ("FilesRange", text::RANGE), ("FilesTier", text::TIER), ("FilesPreview", PREVIEW), ("FilesPreviewText", PREVIEW_TEXT)] {
            for (language, says) in ["zh_cn", "en"].into_iter().zip(says.both()) {
                assert!(iss.lines().any(|l| l.trim_end() == format!("{language}.{name}={says}")), "{language}.{name}");
            }
        }
    }

    #[test]
    fn the_names_and_the_memory_are_those_of_the_settings_page() {
        let computer = Computer { memory: 32 * GB, names: Some(16_360_000), hard_disk: true, searched: Vec::new(), left_out: Vec::new() };
        let best = computer.recommended();
        for (language, mark) in [(Lang::Zh, "（推荐）"), (Lang::En, " (recommended)")] {
            with(language, || {
                assert_eq!(range(FileRange::All), format!("{}{mark}", text::range(FileRange::All)));
                assert_eq!(range(FileRange::Off), text::range(FileRange::Off));
                for t in Tier::ALL {
                    assert_eq!(tier(t, t == best), format!("{}{}", text::tier(t), if t == best { mark } else { "" }));
                    let most = text::mb(t.most(16_360_000));
                    assert!(tier_note(t, FileRange::All, &computer).contains(&most) && tier_note(t, FileRange::Usual, &computer).contains(&most));
                    let personal = tier_note(t, FileRange::Personal, &computer);
                    assert!(!personal.contains("MB"), "{personal}");
                    assert_eq!(personal.contains(text::SLOW.s()), t == Tier::Drive);
                }
                assert!(why(&computer).starts_with(&text::tier_why(&computer)) && why(&computer).ends_with(LATER.s()));
                assert!(!tier_note(best, FileRange::All, &crate::centre::files::unknown()).contains("MB"));
            });
        }
    }
}
