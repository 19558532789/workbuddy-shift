//! P0 回归：升级到「Codeg 下线」之后的版本时，用户机上的旧配置必须仍能读入。
//!
//! 两个失败点都在 `Collector::new`：`settings.json` 的工位钉在已下线的
//! `"codeg"`（`settings::validate` 会判「工位配置无效」），`integrations.json`
//! 里留着 `"codeg": true`（旧校验判「接入策略无效」）。任何一处报错，
//! runtime 都起不来、悬浮窗整块消失，所以这两个迁移必须是**读入时**完成，
//! 而不是等下一次保存。

use super::*;

/// 写入一份「旧版本留下的」配置目录：工位钉在 codeg，接入策略含 codeg。
fn write_retired_home(home: &Home) -> serde_json::Value {
    let mut settings = settings::defaults();
    for id in settings::SOURCES {
        settings["sources"][id]["enabled"] = json!(id == "codex");
    }
    // 旧版本允许任意来源 ID 上皮位；这里把第 1、7 个皮位钉在 codeg 上。
    settings["monitor"]["seats"][0] = json!("codeg");
    settings["monitor"]["seats"][6] = json!("codeg");
    atomic_json(
        &home.0.join(".workbuddy-shift-companion/settings.json"),
        &settings,
    )
    .unwrap();
    let integrations = json!({"codeg": true, "codex": false});
    atomic_json(
        &home.0.join(".workbuddy-shift-companion/integrations.json"),
        &integrations,
    )
    .unwrap();
    settings
}

#[test]
fn retired_codeg_seat_and_integration_do_not_block_startup() {
    let home = Home::new();
    write_retired_home(&home);

    // 1. 读入成功（旧代码在这里返回 Err，runtime 直接退出）。
    let collector = Collector::new(home.0.clone()).expect("旧配置必须仍能读入");

    // 2. 工位归一为 auto，其余工位不受影响。
    assert_eq!(collector.settings["monitor"]["seats"][0], "auto");
    assert_eq!(collector.settings["monitor"]["seats"][6], "auto");
    let seats = collector.settings["monitor"]["seats"].as_array().unwrap();
    assert_eq!(seats.len(), 8);
    assert!(seats.iter().all(|s| s != "codeg"));

    // 3. 未知来源键被丢弃，已知来源的值保持不变。
    let integrations = collector.integrations.as_object().unwrap();
    assert!(!integrations.contains_key("codeg"));
    assert_eq!(integrations.get("codex"), Some(&json!(false)));
}

#[test]
fn retired_integration_key_is_not_written_back_on_save() {
    let home = Home::new();
    write_retired_home(&home);
    let mut collector = Collector::new(home.0.clone()).expect("旧配置必须仍能读入");

    // 保存路径只写 `SOURCES` 内的键：改一个已知来源后，codeg 不该复活。
    collector
        .set_integration_automatic("codex", true)
        .expect("写入接入策略失败");
    let saved: serde_json::Value = serde_json::from_slice(
        &std::fs::read(home.0.join(".workbuddy-shift-companion/integrations.json")).unwrap(),
    )
    .unwrap();
    let saved = saved.as_object().unwrap();
    assert!(!saved.contains_key("codeg"));
    assert_eq!(saved.get("codex"), Some(&json!(true)));

    // `settings_set` 同样把归一后的 auto 写回盘上，旧值不再残留。
    collector
        .request("settings_set", &collector.settings.clone())
        .expect("写入设置失败");
    let saved: serde_json::Value = serde_json::from_slice(
        &std::fs::read(home.0.join(".workbuddy-shift-companion/settings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["monitor"]["seats"][0], "auto");
    assert_eq!(saved["monitor"]["seats"][6], "auto");
}

#[test]
fn unknown_integration_key_type_still_rejected() {
    // 迁移只放过「未知来源」，不放宽已知来源的类型校验——手改错的配置
    // 仍然要在启动时暴露，而不是被静默吞掉。
    let home = Home::new();
    write_retired_home(&home);
    atomic_json(
        &home.0.join(".workbuddy-shift-companion/integrations.json"),
        &json!({"codex": "yes", "codeg": true}),
    )
    .unwrap();
    assert!(Collector::new(home.0.clone()).is_err());

    // 顶层不是对象同样是无效配置。
    atomic_json(
        &home.0.join(".workbuddy-shift-companion/integrations.json"),
        &json!([true]),
    )
    .unwrap();
    assert!(Collector::new(home.0.clone()).is_err());
}
