use serde_json::json;
use std::collections::BTreeSet;

use super::model::{ApplyRequest, Change, ChangeState, Configuration, Field};
use super::resource_plan;

pub(super) fn changes(
    source: &Configuration,
    target: Option<&Configuration>,
    baseline: Option<(&Configuration, &Configuration)>,
) -> Vec<Change> {
    let empty = Configuration::default();
    let initial = target.is_none();
    let target = target.unwrap_or(&empty);
    let mut result = Vec::new();
    for field in [Field::Name, Field::Instructions] {
        let (left, right) = match field {
            Field::Name => (&source.name, &target.name),
            _ => (&source.instructions, &target.instructions),
        };
        let state = if left == right {
            ChangeState::Equal
        } else if let Some((old_left, old_right)) = baseline {
            let (old_left, old_right) = match field {
                Field::Name => (&old_left.name, &old_right.name),
                _ => (&old_left.instructions, &old_right.instructions),
            };
            classify(left != old_left, right != old_right)
        } else if initial {
            ChangeState::SourceChanged
        } else {
            ChangeState::Conflict
        };
        result.push(Change {
            field,
            state,
            source: json!(left),
            target: json!(right),
            removes_bindings: false,
            resource_key: None,
        });
    }
    result.extend(resource_plan::changes(
        Field::Experts,
        (&source.experts, &target.experts),
        baseline.map(|(left, right)| (left.experts.as_slice(), right.experts.as_slice())),
    ));
    result.extend(resource_plan::changes(
        Field::Skills,
        (&source.skills, &target.skills),
        baseline.map(|(left, right)| (left.skills.as_slice(), right.skills.as_slice())),
    ));
    result
}

pub(super) fn classify(source_changed: bool, target_changed: bool) -> ChangeState {
    match (source_changed, target_changed) {
        (false, false) => ChangeState::Equal,
        (true, false) => ChangeState::SourceChanged,
        (false, true) => ChangeState::TargetChanged,
        (true, true) => ChangeState::Conflict,
    }
}

pub(super) fn selected(change: &Change, request: &ApplyRequest) -> bool {
    match &change.resource_key {
        Some(key) => request.resource_keys.contains(key),
        None => request.fields.contains(&change.field),
    }
}

pub(super) fn desired(
    source: &Configuration,
    before: &Configuration,
    request: &ApplyRequest,
) -> Configuration {
    let keys = request.resource_keys.iter().map(String::as_str).collect();
    let mut desired = before.clone();
    if request.fields.contains(&Field::Name) {
        desired.name.clone_from(&source.name);
    }
    if request.fields.contains(&Field::Instructions) {
        desired.instructions.clone_from(&source.instructions);
    }
    desired.experts = resource_plan::merge(Field::Experts, &before.experts, &source.experts, &keys);
    desired.skills = resource_plan::merge(Field::Skills, &before.skills, &source.skills, &keys);
    desired
}

pub(super) fn advance_baseline(
    previous: Option<(&Configuration, &Configuration)>,
    source: &Configuration,
    target: &Configuration,
    planned: &[Change],
    request: &ApplyRequest,
) -> (Configuration, Configuration) {
    let (mut left, mut right) = previous
        .map(|(left, right)| (left.clone(), right.clone()))
        .unwrap_or_default();
    let mut keys = BTreeSet::new();
    for change in planned {
        if change.state != ChangeState::Equal && !selected(change, request) {
            continue;
        }
        if let Some(key) = &change.resource_key {
            keys.insert(key.as_str());
        } else if change.field == Field::Name {
            left.name.clone_from(&source.name);
            right.name.clone_from(&target.name);
        } else {
            left.instructions.clone_from(&source.instructions);
            right.instructions.clone_from(&target.instructions);
        }
    }
    left.experts = resource_plan::merge(Field::Experts, &left.experts, &source.experts, &keys);
    left.skills = resource_plan::merge(Field::Skills, &left.skills, &source.skills, &keys);
    right.experts = resource_plan::merge(Field::Experts, &right.experts, &target.experts, &keys);
    right.skills = resource_plan::merge(Field::Skills, &right.skills, &target.skills, &keys);
    (left, right)
}
