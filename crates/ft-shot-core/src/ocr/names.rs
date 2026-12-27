//! 04's REQ-442. The English names come from Windows, which has them whatever it
//! is shown in.

/// The Chinese name of a language Windows can recognize, for a Windows that is
/// not shown in simplified Chinese and has names in its own language only. A
/// variant that is not listed goes with its tag, so two of them can be told apart.
pub fn chinese_name(tag: &str) -> Option<String> {
    let known = |(listed, _): &&(&str, &str)| {
        let start = tag.get(..listed.len());
        start.is_some_and(|s| s.eq_ignore_ascii_case(listed))
            && matches!(tag.as_bytes().get(listed.len()), None | Some(b'-'))
    };
    let (listed, name) = CHINESE_NAMES.iter().find(known)?;
    Some(if listed.len() == tag.len() {
        (*name).to_owned()
    } else {
        format!("{name}({tag})")
    })
}

/// A variant before the language alone.
const CHINESE_NAMES: [(&str, &str); 36] = [
    ("bs", "波斯尼亚语"),
    ("cs", "捷克语"),
    ("da", "丹麦语"),
    ("de", "德语"),
    ("el", "希腊语"),
    ("en-GB", "英语(英国)"),
    ("en-US", "英语(美国)"),
    ("en", "英语"),
    ("es-ES", "西班牙语(西班牙)"),
    ("es-MX", "西班牙语(墨西哥)"),
    ("es", "西班牙语"),
    ("fi", "芬兰语"),
    ("fr-CA", "法语(加拿大)"),
    ("fr-FR", "法语(法国)"),
    ("fr", "法语"),
    ("hr", "克罗地亚语"),
    ("hu", "匈牙利语"),
    ("it", "意大利语"),
    ("ja", "日语"),
    ("ko", "韩语"),
    ("nb", "挪威语"),
    ("nl", "荷兰语"),
    ("pl", "波兰语"),
    ("pt-BR", "葡萄牙语(巴西)"),
    ("pt-PT", "葡萄牙语(葡萄牙)"),
    ("pt", "葡萄牙语"),
    ("ro", "罗马尼亚语"),
    ("ru", "俄语"),
    ("sk", "斯洛伐克语"),
    ("sl", "斯洛文尼亚语"),
    ("sr-Latn", "塞尔维亚语(拉丁文)"),
    ("sr", "塞尔维亚语"),
    ("sv", "瑞典语"),
    ("tr", "土耳其语"),
    ("zh-Hans", "简体中文"),
    ("zh-Hant", "繁体中文"),
];
