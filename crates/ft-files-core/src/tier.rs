//! The memory tiers (14's REQ-1404), what each may use (PERF-1404) and which one is recommended (REQ-1407).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tier {
    /// 极速: every name as it is, in memory.
    Plain,
    /// 快: every name packed, in memory.
    Packed,
    /// 省内存: the names in the personal folders in memory, the rest packed, on the drive.
    Drive,
}

const MB: u64 = 1 << 20;

impl Tier {
    /// The fastest first.
    pub const ALL: [Tier; 3] = [Tier::Plain, Tier::Packed, Tier::Drive];

    /// The most the file search may keep in memory for so many files and folders, in bytes (PERF-1404).
    pub fn most(self, names: u64) -> u64 {
        let each_million = match self {
            Tier::Plain => 28,
            Tier::Packed => 13,
            Tier::Drive => 5,
        };
        20 * MB + (u128::from(names) * u128::from(each_million * MB) / 1_000_000) as u64
    }
}

/// The tier recommended for a computer: the fastest whose memory is within 2% of what is installed, the smallest if
/// none is, never [`Tier::Drive`] on a hard disk, and [`Tier::Packed`] when the number of names is not known.
pub fn recommended(installed: u64, names: Option<u64>, hard_disk: bool) -> Tier {
    let Some(names) = names else { return Tier::Packed };
    let fits = |t: &Tier| u128::from(t.most(names)) * 50 <= u128::from(installed);
    match Tier::ALL.into_iter().find(fits).unwrap_or(Tier::Drive) {
        Tier::Drive if hard_disk => Tier::Packed,
        t => t,
    }
}

/// How many files and folders a drive has at most, going by its number of file records. A file can have several
/// names: a drive measured with 10.8 million records had 16.2 million.
pub fn names_from_records(records: u64) -> u64 {
    records.saturating_mul(8) / 5
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn recommends_by_installed_memory() {
        let names = Some(16_200_000);
        for (installed, want) in [(32, Tier::Plain), (16, Tier::Packed), (8, Tier::Drive), (2, Tier::Drive)] {
            assert_eq!(recommended(installed * GB, names, false), want, "{installed} GB");
        }
        assert_eq!(recommended(8 * GB, names, true), Tier::Packed);
        assert_eq!(recommended(32 * GB, names, true), Tier::Plain);
        assert_eq!(recommended(4 * GB, None, false), Tier::Packed);
        assert_eq!(recommended(8 * GB, Some(500_000), false), Tier::Plain);
    }

    #[test]
    fn what_a_tier_may_use() {
        assert_eq!(Tier::Plain.most(16_000_000), (20 + 28 * 16) * MB);
        assert_eq!(Tier::Drive.most(0), 20 * MB);
        assert_eq!(names_from_records(10_000_000), 16_000_000);
    }
}
