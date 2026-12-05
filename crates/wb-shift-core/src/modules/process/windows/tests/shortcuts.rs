// 快捷方式（`.lnk`）解析与 `InstallLocation` 拼接的单测（issue #74 / T11）。
//
// 夹具是**按 MS-SHLLINK 结构现场拼出来的真实字节**（不是文本模拟）：这样才能覆盖
// 偏移表、宽字符定长字段、ExtraData 块序列这些「读错一个偏移就全错」的地方。
// 用例不依赖 Windows：解析是纯函数，任何平台都能跑。

/// `LinkInfo` 的构造参数（ANSI / Unicode 两套字段各自可选）。
struct LinkInfoSpec {
    ansi_base: Option<&'static str>,
    ansi_suffix: Option<&'static str>,
    unicode_base: Option<&'static str>,
    unicode_suffix: Option<&'static str>,
}

/// `.lnk` 字节构造器。默认写出「真实安装器常见」的最小合法结构。
struct LnkBuilder {
    id_list: bool,
    unicode: bool,
    link_info: Option<LinkInfoSpec>,
    name: Option<&'static str>,
    relative_path: Option<&'static str>,
    working_dir: Option<&'static str>,
    /// `(ANSI 目标, Unicode 目标)`：ExtraData 里的 `EnvironmentVariableDataBlock`。
    env: Option<(&'static str, &'static str)>,
}

impl Default for LnkBuilder {
    fn default() -> Self {
        Self {
            id_list: true,
            unicode: true,
            link_info: None,
            name: None,
            relative_path: None,
            working_dir: None,
            env: None,
        }
    }
}

fn ansi_z(text: &str) -> Vec<u8> {
    let mut out = text.as_bytes().to_vec();
    out.push(0);
    out
}

fn wide_z(text: &str) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for unit in text.encode_utf16() {
        out.extend(unit.to_le_bytes());
    }
    out.extend([0u8, 0]);
    out
}

fn build_link_info(spec: &LinkInfoSpec) -> Vec<u8> {
    let unicode_header = spec.unicode_base.is_some() || spec.unicode_suffix.is_some();
    let header_size: usize = if unicode_header { 0x24 } else { 0x1C };
    // VolumeID：大小 0x11，driveType = 3（固定盘），label 偏移指向紧随其后的空串。
    let volume: Vec<u8> = {
        let mut out = Vec::new();
        out.extend((0x11u32).to_le_bytes());
        out.extend((3u32).to_le_bytes());
        out.extend((0u32).to_le_bytes());
        out.extend((0x10u32).to_le_bytes());
        out.push(0);
        out
    };
    let ansi_base = spec.ansi_base.map(ansi_z);
    let ansi_suffix = spec.ansi_suffix.map(ansi_z);
    let unicode_base = spec.unicode_base.map(wide_z);
    let unicode_suffix = spec.unicode_suffix.map(wide_z);

    let volume_off = header_size as u32;
    let mut cursor = header_size + volume.len();
    let take = |bytes: &Option<Vec<u8>>, cursor: &mut usize| -> u32 {
        match bytes {
            Some(data) => {
                let offset = *cursor as u32;
                *cursor += data.len();
                offset
            }
            None => 0,
        }
    };
    let local_off = take(&ansi_base, &mut cursor);
    let suffix_off = take(&ansi_suffix, &mut cursor);
    let local_u_off = take(&unicode_base, &mut cursor);
    let suffix_u_off = take(&unicode_suffix, &mut cursor);
    let total = cursor as u32;

    // 头部按声明长度补零：真机上 0x1C / 0x24 都比「字段表」多 4 字节，先开一个
    // `header_size` 长的块再按偏移写字段，`VolumeIDOffset` 才不会指到字段表里面去。
    let mut header = vec![0u8; header_size];
    header[0..4].copy_from_slice(&total.to_le_bytes());
    let flags: u32 = if ansi_base.is_some() { 0x01 } else { 0x00 };
    header[4..8].copy_from_slice(&flags.to_le_bytes());
    header[8..12].copy_from_slice(&volume_off.to_le_bytes());
    header[12..16].copy_from_slice(&local_off.to_le_bytes());
    header[16..20].copy_from_slice(&0u32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
    header[20..24].copy_from_slice(&suffix_off.to_le_bytes());
    if unicode_header {
        header[24..28].copy_from_slice(&local_u_off.to_le_bytes());
        header[28..32].copy_from_slice(&suffix_u_off.to_le_bytes());
    }

    let mut out: Vec<u8> = header;
    out.extend(volume);
    for part in [ansi_base, ansi_suffix, unicode_base, unicode_suffix] {
        if let Some(data) = part {
            out.extend(data);
        }
    }
    assert_eq!(
        out.len(),
        total as usize,
        "LinkInfo 实际长度必须等于自己声明的 HeaderSize"
    );
    out
}

fn build_lnk(spec: &LnkBuilder) -> Vec<u8> {
    let mut flags: u32 = 0;
    if spec.id_list {
        flags |= 0x0000_0001;
    }
    if spec.link_info.is_some() {
        flags |= 0x0000_0002;
    }
    if spec.name.is_some() {
        flags |= 0x0000_0004;
    }
    if spec.relative_path.is_some() {
        flags |= 0x0000_0008;
    }
    if spec.working_dir.is_some() {
        flags |= 0x0000_0010;
    }
    if spec.unicode {
        flags |= 0x0000_0080;
    }

    let mut out: Vec<u8> = Vec::with_capacity(1024);
    out.extend((0x4Cu32).to_le_bytes()); // HeaderSize
    // LinkCLSID 00021401-0000-0000-C000-000000000046
    out.extend([
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ]);
    out.extend(flags.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // FileAttributes
    out.extend([0u8; 24]); // 三个 FILETIME
    out.extend(0u32.to_le_bytes()); // FileSize
    out.extend(0u32.to_le_bytes()); // IconIndex
    out.extend(1u32.to_le_bytes()); // ShowCommand = SW_SHOWNORMAL
    out.extend([0u8; 12]); // HotKey(2) / Reserved(2) / Reserved2(4) / Reserved3(4)
    assert_eq!(out.len(), 0x4C, "头部长度必须等于 HeaderSize");

    if spec.id_list {
        // IDListSize 含自身 2 字节；末端 ItemID 是 2 字节的 0。
        out.extend((4u16).to_le_bytes());
        out.extend([0x00, 0x00]);
    }
    if let Some(info) = spec.link_info.as_ref() {
        out.extend(build_link_info(info));
    }
    // StringData
    let strings: [Option<&'static str>; 3] = [spec.name, spec.relative_path, spec.working_dir];
    for text in strings.into_iter().flatten() {
        let count = text.chars().count() as u16;
        out.extend(count.to_le_bytes());
        out.extend(if spec.unicode {
            wide_z(text)
        } else {
            ansi_z(text)
        });
    }
    // ExtraData
    if let Some((ansi_target, unicode_target)) = spec.env {
        let block_size: u32 = 8 + 260 + 520;
        out.extend(block_size.to_le_bytes());
        out.extend((0xA000_0001u32).to_le_bytes());
        let mut ansi_field = [0u8; 260];
        let ansi_bytes = ansi_target.as_bytes();
        let copied = ansi_bytes.len().min(259);
        ansi_field[..copied].copy_from_slice(&ansi_bytes[..copied]);
        out.extend(ansi_field);
        let mut unicode_field = [0u8; 520];
        let mut offset = 0usize;
        for unit in unicode_target.encode_utf16().take(259) {
            unicode_field[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
            offset += 2;
        }
        out.extend(unicode_field);
        out.extend(0u32.to_le_bytes()); // TerminalBlock
    }
    out
}

fn candidate_strings(bytes: &[u8]) -> Vec<String> {
    shortcut_candidates_from_bytes(bytes)
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn lnk_link_info_ansi_target_is_parsed() {
    let bytes = build_lnk(&LnkBuilder {
        unicode: false,
        link_info: Some(LinkInfoSpec {
            ansi_base: Some("D:\\Apps\\WorkBuddy\\WorkBuddy.exe"),
            ansi_suffix: None,
            unicode_base: None,
            unicode_suffix: None,
        }),
        ..LnkBuilder::default()
    });
    assert_eq!(
        candidate_strings(&bytes),
        vec![r"D:\Apps\WorkBuddy\WorkBuddy.exe".to_string()]
    );
}

#[test]
fn lnk_link_info_unicode_target_survives_non_ascii_path() {
    // 简中机器上「安装到中文目录」是真实场景；ANSI 字段在这种机器上是 GBK，
    // 所以必须优先读 Unicode 字段。
    let bytes = build_lnk(&LnkBuilder {
        unicode: true,
        link_info: Some(LinkInfoSpec {
            ansi_base: Some("D:\\"),
            ansi_suffix: None,
            unicode_base: Some("D:\\工具\\WorkBuddy\\WorkBuddy.exe"),
            unicode_suffix: None,
        }),
        ..LnkBuilder::default()
    });
    let candidates = candidate_strings(&bytes);
    assert_eq!(
        candidates.first().map(String::as_str),
        Some(r"D:\工具\WorkBuddy\WorkBuddy.exe")
    );
}

#[test]
fn lnk_env_block_target_wins_and_expands_variables() {
    let bytes = build_lnk(&LnkBuilder {
        env: Some((
            "%ProgramFiles%\\WorkBuddy\\WorkBuddy.exe",
            "%ProgramFiles%\\WorkBuddy\\WorkBuddy.exe",
        )),
        link_info: Some(LinkInfoSpec {
            ansi_base: Some("C:\\Old\\WorkBuddy.exe"),
            ansi_suffix: None,
            unicode_base: None,
            unicode_suffix: None,
        }),
        ..LnkBuilder::default()
    });
    let fields = parse_shortcut_fields(&bytes).expect("parse fields");
    let expanded = shortcut_candidates(&fields, |name| {
        (name == "ProgramFiles").then(|| "D:\\PF".to_string())
    });
    let text: Vec<String> = expanded
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        text.first().map(String::as_str),
        Some(r"D:\PF\WorkBuddy\WorkBuddy.exe"),
        "环境变量块优先于 LinkInfo：{text:?}"
    );
    assert!(
        text.contains(&r"C:\Old\WorkBuddy.exe".to_string()),
        "LinkInfo 仍作为后备候选保留: {text:?}"
    );
}

#[test]
fn lnk_working_dir_plus_relative_path_is_last_resort() {
    let bytes = build_lnk(&LnkBuilder {
        unicode: false,
        link_info: None,
        working_dir: Some("E:\\Portable\\WorkBuddy"),
        relative_path: Some("WorkBuddy.exe"),
        ..LnkBuilder::default()
    });
    assert_eq!(
        candidate_strings(&bytes),
        vec![r"E:\Portable\WorkBuddy\WorkBuddy.exe".to_string()]
    );
}

#[test]
fn lnk_relative_only_candidates_are_dropped() {
    // 只有相对路径、没有工作目录：无法解析成绝对路径，必须丢弃而不是猜。
    let bytes = build_lnk(&LnkBuilder {
        unicode: false,
        relative_path: Some("WorkBuddy.exe"),
        ..LnkBuilder::default()
    });
    assert!(candidate_strings(&bytes).is_empty());
}

#[test]
fn lnk_parse_rejects_malformed_input() {
    // 空 / 太短 / 头部长度不对 / IDList 大小为 1（含自身不足）/ IDList 越界。
    assert!(parse_shortcut_fields(&[]).is_none());
    assert!(parse_shortcut_fields(b"not a shortcut").is_none());
    let mut wrong_header = build_lnk(&LnkBuilder::default());
    wrong_header[..4].copy_from_slice(&(0x50u32).to_le_bytes());
    assert!(parse_shortcut_fields(&wrong_header).is_none());

    let mut bad_id_list = build_lnk(&LnkBuilder::default());
    bad_id_list[0x4C..0x4E].copy_from_slice(&(1u16).to_le_bytes());
    assert!(parse_shortcut_fields(&bad_id_list).is_none());

    let mut truncated = build_lnk(&LnkBuilder::default());
    truncated.truncate(0x4E);
    assert!(parse_shortcut_fields(&truncated).is_none());
}

#[test]
fn lnk_missing_link_info_still_yields_env_target() {
    let bytes = build_lnk(&LnkBuilder {
        id_list: false,
        link_info: None,
        env: Some((
            "C:\\WorkBuddy\\WorkBuddy.exe",
            "C:\\WorkBuddy\\WorkBuddy.exe",
        )),
        ..LnkBuilder::default()
    });
    assert_eq!(
        candidate_strings(&bytes),
        vec![r"C:\WorkBuddy\WorkBuddy.exe".to_string()]
    );
}

#[test]
fn expand_percent_vars_keeps_unknown_variables() {
    assert_eq!(
        expand_percent_vars("%ProgramFiles%\\WorkBuddy", |name| {
            (name == "ProgramFiles").then(|| "D:\\PF".to_string())
        }),
        "D:\\PF\\WorkBuddy"
    );
    // 认不出的变量原样保留：截断成 `\WorkBuddy` 会指向当前盘根下的同名目录。
    assert_eq!(
        expand_percent_vars("%Nope%\\WorkBuddy", |_| None),
        "%Nope%\\WorkBuddy"
    );
    // 单个孤立的 `%` 不得吞掉后面的字符。
    assert_eq!(expand_percent_vars("50%\\WorkBuddy", |_| None), "50%\\WorkBuddy");
    assert_eq!(
        expand_percent_vars("%ProgramFiles%", |_| Some("  ".to_string())),
        "%ProgramFiles%"
    );
}

#[test]
fn shortcut_search_dirs_covers_start_menu_and_all_desktops() {
    let dirs = shortcut_search_dirs(
        Some(r"C:\Users\Zhou\AppData\Roaming"),
        Some(r"C:\ProgramData"),
        Some(r"C:\Users\Zhou"),
        Some(r"C:\Users\Public"),
        Some(r"D:\OneDrive"),
    );
    let text: Vec<String> = dirs
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        text,
        vec![
            r"C:\Users\Zhou\AppData\Roaming\Microsoft\Windows\Start Menu\Programs".to_string(),
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs".to_string(),
            r"C:\Users\Zhou\Desktop".to_string(),
            r"C:\Users\Public\Desktop".to_string(),
            r"D:\OneDrive\Desktop".to_string(),
        ]
    );
    // 全缺 → 空集（不能在空环境里拼出 `\Desktop`）。
    assert!(shortcut_search_dirs(None, None, None, None, None).is_empty());
    assert!(shortcut_search_dirs(Some("   "), Some(""), None, None, None).is_empty());
}

#[test]
fn install_location_candidates_join_and_skip_invalid_values() {
    assert_eq!(
        install_location_exe_candidates(r"D:\Tools\WorkBuddy", WbVariant::Cn),
        vec![PathBuf::from(r"D:\Tools\WorkBuddy\WorkBuddy.exe")]
    );
    // 带引号 / 结尾分隔符：仍然可用，且不产生 `\\`。
    assert_eq!(
        install_location_exe_candidates(r#""D:\Tools\WorkBuddy\""#, WbVariant::Cn),
        vec![PathBuf::from(r"D:\Tools\WorkBuddy\WorkBuddy.exe")]
    );
    // 国际版按自己的映像名拼，绝不串档位。
    assert_eq!(
        install_location_exe_candidates(r"D:\Tools\WorkBuddyAI", WbVariant::Ai),
        vec![PathBuf::from(r"D:\Tools\WorkBuddyAI\WorkBuddyAI.exe")]
    );
    // 空 / 纯空白 / 相对路径 / 只有盘符都跳过（相对路径会落在当前工作目录，容易误判）。
    assert!(install_location_exe_candidates("", WbVariant::Cn).is_empty());
    assert!(install_location_exe_candidates("   ", WbVariant::Cn).is_empty());
    assert!(install_location_exe_candidates(r"Tools\WorkBuddy", WbVariant::Cn).is_empty());
    assert!(install_location_exe_candidates(r"C:", WbVariant::Cn).is_empty());
    // UNC（网络共享安装）算绝对路径，必须放行——它不在盘符规则里，但真实存在。
    assert_eq!(
        install_location_exe_candidates(r"\\server\share\WorkBuddy", WbVariant::Cn),
        vec![PathBuf::from(r"\\server\share\WorkBuddy\WorkBuddy.exe")]
    );
}

#[test]
fn registry_lines_recognize_install_location_prefix() {
    let stdout = concat!(
        "IL|D:\\Tools\\WorkBuddy\n",
        "IL|relative\\dir\n",
        "IL|D:\\Tools\\WorkBuddy\n",
        "C:\\Users\\Zhou\\AppData\\Local\\Programs\\WorkBuddy\\WorkBuddy.exe\n"
    );
    assert_eq!(
        parse_windows_registry_path_lines(stdout, WbVariant::Cn),
        vec![
            PathBuf::from(r"D:\Tools\WorkBuddy\WorkBuddy.exe"),
            PathBuf::from(r"C:\Users\Zhou\AppData\Local\Programs\WorkBuddy\WorkBuddy.exe"),
        ],
        "InstallLocation 去重后与 DisplayIcon 结果并列；相对路径被跳过"
    );
    // 国际版按自己的映像名拼，因此同一行 InstallLocation 也会产出一个**只以 AI 名结尾**
    // 的候选（文件是否存在由后续 `is_existing_workbuddy_exe` 判，解析阶段不看磁盘）。
    let ai = parse_windows_registry_path_lines(stdout, WbVariant::Ai);
    assert_eq!(
        ai,
        vec![PathBuf::from(r"D:\Tools\WorkBuddy\WorkBuddyAI.exe")],
        "国际版不得串用国内版的 DisplayIcon 行: {ai:?}"
    );
}
