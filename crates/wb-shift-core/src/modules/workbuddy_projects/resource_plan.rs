use std::collections::BTreeSet;

use serde_json::json;

use super::model::{Change, ChangeState, Field, Resource};
use super::plan::classify;

fn key(field: Field, resource: &Resource) -> String {
    let prefix = if field == Field::Experts {
        "experts"
    } else {
        "skills"
    };
    format!("{prefix}:{}/{}", resource.provider, resource.origin())
}

fn matches(source: Option<&Resource>, target: Option<&Resource>) -> bool {
    match (source, target) {
        (Some(source), Some(target)) => {
            source.same_definition(target) && source.ready() && target.ready()
        }
        (None, None) => true,
        _ => false,
    }
}

type Pair<'a> = (&'a [Resource], &'a [Resource]);

pub(super) fn changes(
    field: Field,
    (source, target): Pair<'_>,
    bases: Option<Pair<'_>>,
) -> Vec<Change> {
    let mut visited = BTreeSet::new();
    source
        .iter()
        .chain(target)
        .filter_map(|item| {
            let item_key = key(field, item);
            if !visited.insert(item_key.clone()) {
                return None;
            }
            let find = |items: &'_ [Resource]| {
                items
                    .iter()
                    .find(|other| item.same_identity(other))
                    .cloned()
            };
            let left = find(source);
            let right = find(target);
            let state = if matches(left.as_ref(), right.as_ref()) {
                ChangeState::Equal
            } else if let Some((old_source, old_target)) = bases {
                classify(left != find(old_source), right != find(old_target))
            } else {
                match (&left, &right) {
                    (Some(_), None) => ChangeState::SourceChanged,
                    (None, Some(_)) => ChangeState::TargetChanged,
                    _ => ChangeState::Conflict,
                }
            };
            let removes_bindings = right.as_ref().is_some_and(|right| {
                left.as_ref()
                    .is_none_or(|left| right.is_custom() && !left.same_definition(right))
            });
            Some(Change {
                field,
                state,
                source: json!(left.into_iter().collect::<Vec<_>>()),
                target: json!(right.into_iter().collect::<Vec<_>>()),
                removes_bindings,
                resource_key: Some(item_key),
            })
        })
        .collect()
}

pub(super) fn merge(
    field: Field,
    current: &[Resource],
    source: &[Resource],
    keys: &BTreeSet<&str>,
) -> Vec<Resource> {
    let mut merged = current.to_vec();
    for item in &mut merged {
        if keys.contains(key(field, item).as_str()) {
            if let Some(desired) = source.iter().find(|source| item.same_identity(source)) {
                *item = desired.clone();
            }
        }
    }
    merged.retain(|item| {
        !keys.contains(key(field, item).as_str())
            || source.iter().any(|source| item.same_identity(source))
    });
    for item in source {
        if keys.contains(key(field, item).as_str())
            && !merged.iter().any(|existing| item.same_identity(existing))
        {
            merged.push(item.clone());
        }
    }
    merged
}
