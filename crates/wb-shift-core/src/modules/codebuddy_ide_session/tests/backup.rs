// 备份是数据安全的最后一道防线，这两组用例守住两条硬规则：
//
// 1. **覆盖同步先备份目标正文**：备份不成 → 同步中止，目标原文件一个字节都不改；
// 2. **备份目录唯一命名**：同一秒内连续两次操作必须留下两份备份（旧实现撞名时
//    `remove_file` 掉同名备份，第二份会静默抹掉第一份）。
//
// 全部走 `*_in` 注入版本：临时库 + 临时正文根 + 临时备份根，不读写真实 `~/.codebuddy`。

use crate::modules::backup::new_backup_dir;
use crate::modules::codebuddy_ide_session::backup::{backup_database_in, BODY_BACKUP_KIND, DB_BACKUP_KIND};
use crate::modules::codebuddy_ide_session::content::replace_body_in;
use crate::modules::codebuddy_ide_session::copy::copy_db_sessions_in;
use crate::modules::vscode_session::CopyItem;

/// 某目录下的子目录（按名字排序，便于断言数量）。
fn subdirs(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// 正文根下的所有 `.jsonl`（两层布局，与 `body_index` 同口径）。
fn jsonl_files(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(jsonl_files(&path));
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("jsonl") {
            found.push(path);
        }
    }
    found
}

/// 覆盖同步（`Diverge` 组的 Overwrite）写目标正文前，必须把**目标原正文**整份备份下来。
#[test]
fn overwrite_backs_up_the_target_body_before_writing() {
    let root = content_temp_root("overwrite-backup");
    let db = root.join("codebuddy.db");
    let projects = root.join("projects");
    let target_body = seed(&db, &projects);
    let before = std::fs::read(&target_body).unwrap();
    let backup_root = root.join("backups");

    // 覆盖 = 把来源正文写成目标 id 的版本（与 `db_sync` 的 Overwrite 同口径；
    // 那边由共享的 `modules::rewrite::rewrite_ids_in_text` 逐行精确改写 id）。
    let incoming = body_text(SRC_ID).replace("你好", "覆盖进来的内容");
    let written = replace_body_in(&projects, &backup_root, SRC_ID, &incoming).expect("覆盖应当成功");
    assert!(written > 0);

    // 备份里必须是**覆盖前**的原文，且一个字节都不差。
    let kind_root = backup_root.join(BODY_BACKUP_KIND);
    let dirs = subdirs(&kind_root);
    assert_eq!(dirs.len(), 1, "覆盖前应当恰好留下一份备份：{dirs:?}");
    let backed = dirs[0].join(format!("{SRC_ID}.jsonl"));
    assert_eq!(
        std::fs::read(&backed).unwrap(),
        before,
        "备份内容必须等于覆盖前原文"
    );

    // 目标确实被覆盖了（证明这条用例走的是真实写入路径，不是空转）。
    let after = std::fs::read(&target_body).unwrap();
    assert_ne!(after, before);
    assert!(String::from_utf8_lossy(&after).contains("覆盖进来的内容"));

    let _ = std::fs::remove_dir_all(&root);
}

/// 备份根不可写 → 同步返回 `Err`，目标原文件字节不变。
///
/// 「不可写」用**同名的普通文件**占住备份根来造：跨平台都必然让 `create_dir_all` 失败
/// （Windows 上目录的只读位并不阻止新建文件，用 chmod 造不出这个现场）。
#[test]
fn overwrite_stops_and_keeps_the_target_when_the_backup_cannot_be_written() {
    let root = content_temp_root("overwrite-backup-blocked");
    let db = root.join("codebuddy.db");
    let projects = root.join("projects");
    let target_body = seed(&db, &projects);
    let before = std::fs::read(&target_body).unwrap();

    let blocked = root.join("backups");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let incoming = body_text(SRC_ID).replace("你好", "不该落盘的内容");
    let error = replace_body_in(&projects, &blocked, SRC_ID, &incoming)
        .expect_err("备份失败必须中止覆盖");

    assert!(error.contains("已停止同步"), "{error}");
    assert!(
        error.contains("backups") || error.contains("备份"),
        "错误里要能看出备份路径：{error}"
    );
    assert_eq!(
        std::fs::read(&target_body).unwrap(),
        before,
        "备份失败时目标正文一个字节都不能变"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// 备份失败即中止：库里没有新行、`projects/` 下没有新正文（先备份再动任何东西）。
#[test]
fn db_copy_aborts_before_writing_anything_when_the_backup_fails() {
    let root = content_temp_root("copy-backup-blocked");
    let db = root.join("codebuddy.db");
    let projects = root.join("projects");
    seed(&db, &projects);
    let bodies_before = jsonl_files(&projects);
    assert_eq!(bodies_before.len(), 1, "起始现场应只有一条正文");

    // 备份根被同名文件占住：`VACUUM INTO` 的目标目录建不出来。
    let blocked = root.join("backups");
    std::fs::write(&blocked, b"not a directory").unwrap();

    let items = [CopyItem {
        workspace_hash: "workspace".to_string(),
        conversation_id: SRC_ID.to_string(),
        project_key: None,
        store: Some("db".to_string()),
    }];
    let refs: Vec<&CopyItem> = items.iter().collect();
    let error = copy_db_sessions_in(
        &db,
        &projects,
        &blocked,
        CONTENT_SRC_UID,
        CONTENT_DST_UID,
        &refs,
    )
    .expect_err("备份失败必须中止整批复制");
    assert!(error.contains("已停止复制"), "{error}");

    // 库里不得多出副本行。
    let conn = rusqlite::Connection::open(&db).unwrap();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1, "备份失败后库里不得出现新行");
    // 正文目录不得出现新文件。
    assert_eq!(
        jsonl_files(&projects),
        bodies_before,
        "备份失败后不得写入任何新正文"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// 同一秒内连续两次备份：两个目录都在，且内容各自独立（互不覆盖）。
#[test]
fn same_second_backups_do_not_collide() {
    let root = content_temp_root("same-second");
    let kind_root = root.join(DB_BACKUP_KIND);

    // 连做三次：`utc_iso()` 只有秒粒度，旧实现三次会落到同一个目录并删掉前一份。
    let mut created: Vec<PathBuf> = Vec::new();
    for index in 0..3 {
        let dir = new_backup_dir(&kind_root).expect("备份目录应当建得出来");
        std::fs::write(dir.join("codebuddy.db"), format!("{{}} {index}")).unwrap();
        created.push(dir);
    }
    let mut distinct = created.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 3, "三次备份必须是三个不同目录：{created:?}");
    // 每一份都还在（旧实现会 remove_file 掉前面那份）。
    for (index, dir) in created.iter().enumerate() {
        assert_eq!(
            std::fs::read_to_string(dir.join("codebuddy.db")).unwrap(),
            format!("{{}} {index}")
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// 两次 `VACUUM INTO` 备份（复制 / 迁移的前置动作）：两份完整快照都留下。
#[test]
fn two_database_backups_in_the_same_second_both_survive() {
    let root = content_temp_root("db-backup-twice");
    let db = root.join("codebuddy.db");
    seed(&db, &root.join("projects"));
    let kind_root = root.join(DB_BACKUP_KIND);

    let first = backup_database_in(&db, &kind_root).expect("第一次备份应当成功");
    let second = backup_database_in(&db, &kind_root).expect("第二次备份应当成功");
    assert_ne!(first, second, "同一秒内两次备份不得复用同一个目录");

    for path in [&first, &second] {
        assert!(path.is_file(), "备份文件必须存在：{}", path.display());
        // 快照必须是可打开的完整库，而不是半截文件。
        let conn = rusqlite::Connection::open(path).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM conversations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1, "备份快照里应当有一行会话：{}", path.display());
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// 重复迁移：每次都新建备份目录，`copied` / 报告里的 `backup` 各自独立。
#[test]
fn repeated_migration_keeps_every_backup() {
    let root = content_temp_root("migrate-backup-twice");
    let db = root.join("codebuddy.db");
    seed_db(&db);
    let kind_root = root.join(DB_BACKUP_KIND);
    let ids = vec![ID_A.to_string()];

    let first = migrate_sessions_in(&db, &kind_root, SRC, DST, &ids).expect("第一次迁移应当成功");
    // 第二次已经没有可迁移的行（全被跳过），但仍必须留下**第二份**备份。
    let second = migrate_sessions_in(&db, &kind_root, SRC, DST, &ids).expect("第二次迁移应当成功");

    let first_backup = first["backup"].as_str().unwrap();
    let second_backup = second["backup"].as_str().unwrap();
    assert_ne!(first_backup, second_backup, "两次迁移不得复用同一个备份文件");
    assert!(Path::new(first_backup).is_file(), "{first_backup}");
    assert!(Path::new(second_backup).is_file(), "{second_backup}");

    let _ = std::fs::remove_dir_all(&root);
}
