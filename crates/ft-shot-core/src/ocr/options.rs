//! How a result is shown and what happens to it. The launcher keeps these with
//! the other settings; a result window can change them too.
use serde::{Deserialize, Serialize};

/// How the recognised words become text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// One line for each line of the picture.
    #[default]
    Lines,
    Paragraphs,
    OneLine,
    /// Columns apart by a tab, as a spreadsheet takes them.
    Table,
    /// Indents and gaps as spaces, for code and lists.
    Spaces,
}

impl Layout {
    pub const ALL: [Self; 5] = [
        Self::Lines,
        Self::Paragraphs,
        Self::OneLine,
        Self::Table,
        Self::Spaces,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Lines => "按原图换行",
            Self::Paragraphs => "合并成段落",
            Self::OneLine => "合并成一行",
            Self::Table => "表格（可贴进 Excel）",
            Self::Spaces => "保留缩进和间距",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Small,
    #[default]
    Normal,
    Large,
    Huge,
}

impl TextSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Normal, Self::Large, Self::Huge];

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "小",
            Self::Normal => "标准",
            Self::Large => "大",
            Self::Huge => "特大",
        }
    }

    /// Of the size Windows uses for messages.
    pub fn percent(self) -> i32 {
        match self {
            Self::Small => 100,
            Self::Normal => 120,
            Self::Large => 150,
            Self::Huge => 200,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recognition {
    /// None for the one of the system.
    pub language: Option<String>,
    pub layout: Layout,
    /// Copy the text as soon as it is there.
    pub copy: bool,
    /// Show the picture beside the text.
    pub picture: bool,
    /// Frame the recognised words in the picture.
    pub marks: bool,
    pub size: TextSize,
}

impl Default for Recognition {
    fn default() -> Self {
        Self {
            language: None,
            layout: Layout::default(),
            copy: false,
            picture: true,
            marks: false,
            size: TextSize::default(),
        }
    }
}
