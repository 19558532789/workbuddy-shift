use super::model::{ApplyRequest, ChangeState, Configuration, Field, Resource};
use super::plan::{advance_baseline, changes, desired};

fn project(name: &str, instructions: &str) -> Configuration {
    Configuration {
        name: name.into(),
        instructions: instructions.into(),
        ..Configuration::default()
    }
}

fn custom(id: &str, source_id: Option<&str>, version: &str) -> Resource {
    Resource {
        id: id.into(),
        name: "Expert".into(),
        provider: "custom".into(),
        source_id: source_id.map(str::to_string),
        version: Some(version.into()),
        description: None,
        status: None,
    }
}

fn selection(fields: Vec<Field>, resource_keys: Vec<String>) -> ApplyRequest {
    ApplyRequest {
        preview_token: String::new(),
        fields,
        resource_keys,
        session_ids: vec![],
        acknowledged_removals: false,
    }
}

#[test]
fn first_copy_requires_native_configuration() {
    let source = project("Project", "Instructions");
    let plan = changes(&source, None, None);
    assert_eq!(plan[0].state, ChangeState::SourceChanged);
    assert_eq!(plan[1].state, ChangeState::SourceChanged);
    assert_eq!(plan.len(), 2);
}

#[test]
fn pair_compares_both_sides_against_their_own_base() {
    let base = project("Project", "Original");
    let source = project("Renamed", "Source edit");
    let target = project("Project", "Target edit");
    let plan = changes(&source, Some(&target), Some((&base, &base)));
    assert_eq!(plan[0].state, ChangeState::SourceChanged);
    assert_eq!(plan[1].state, ChangeState::Conflict);

    let (left, right) = advance_baseline(
        Some((&base, &base)),
        &source,
        &target,
        &plan,
        &selection(vec![Field::Name], vec![]),
    );
    assert_eq!(left.instructions, base.instructions);
    assert_eq!(right.instructions, base.instructions);
    assert_eq!(left.name, source.name);
}

#[test]
fn disjoint_resource_changes_preserve_target_only_additions() {
    let base = project("Project", "");
    let mut source = base.clone();
    source.skills = vec![custom("source-skill", None, "1")];
    let mut target = base.clone();
    target.skills = vec![custom("target-skill", None, "1")];
    let changes = changes(&source, Some(&target), Some((&base, &base)));
    assert_eq!(changes[2].state, ChangeState::SourceChanged);
    assert_eq!(changes[3].state, ChangeState::TargetChanged);
    let request = selection(vec![], vec![changes[2].resource_key.clone().unwrap()]);
    let combined = desired(&source, &target, &request);
    assert_eq!(
        combined.skills,
        [target.skills[0].clone(), source.skills[0].clone()]
    );
    let (_, updated_base) =
        advance_baseline(Some((&base, &base)), &source, &combined, &changes, &request);
    assert_eq!(updated_base.skills, source.skills);
}

#[test]
fn target_id_maps_to_custom_resource_source_identity() {
    let mut source = project("Project", "");
    let mut target = source.clone();
    source.experts = vec![custom("source-expert", None, "1")];
    target.experts = vec![custom("target-expert", Some("source-expert"), "1")];
    assert_eq!(
        changes(&source, Some(&target), None)[2].state,
        ChangeState::Equal
    );
    source.experts[0].version = Some("2".into());
    assert_eq!(
        changes(&source, Some(&target), None)[2].state,
        ChangeState::Conflict
    );
    source.experts.clear();
    assert!(changes(&source, Some(&target), None)[2].removes_bindings);
}
