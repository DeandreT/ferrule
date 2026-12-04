//! Read-only presentation for join, generated sequence, and mixed-content scopes.

use egui::Ui;

pub(super) fn generated_sequence_label(sequence: &mapping::SequenceExpr) -> &'static str {
    match sequence {
        mapping::SequenceExpr::Tokenize { .. } => "Split text",
        mapping::SequenceExpr::TokenizeByLength { .. } => "Fixed-length text",
        mapping::SequenceExpr::TokenizeRegex { .. } => "Regular expression",
        mapping::SequenceExpr::Generate { .. } => "Integer range",
        mapping::SequenceExpr::FilterMapV1(_) => "Filter/map",
        mapping::SequenceExpr::RecursiveCollect { .. } => "Recursive collection",
        mapping::SequenceExpr::OwnedRecursiveCollect(_) => "Owned recursive collection",
    }
}

pub(super) fn join_summary(id: mapping::JoinId, plan: &mapping::JoinPlan) -> String {
    format!(
        "inner join #{} ({} sources, {} conditions)",
        id.get(),
        plan.sources().count(),
        plan.stages()
            .map(|(_, conditions)| conditions.iter().count())
            .sum::<usize>()
    )
}

fn join_source_label(source: &mapping::JoinSource) -> String {
    match source {
        mapping::JoinSource::Collection(source) if source.collection().is_empty() => {
            "Current rows".to_string()
        }
        mapping::JoinSource::Collection(source) => source.collection().join("/"),
        mapping::JoinSource::Computed(computed) => match computed.value() {
            mapping::ComputedJoinValue::Scalar(node) => {
                format!("computed key {} (node {node})", computed.id())
            }
            mapping::ComputedJoinValue::Sequence(sequence) => format!(
                "computed key {} ({} sequence)",
                computed.id(),
                sequence.kind_name()
            ),
        },
    }
}

pub(super) fn join_condition_label(source: &mapping::JoinSource, key: &mapping::JoinKey) -> String {
    let left = match key.left() {
        mapping::JoinKeyLeft::Collection { collection, path } => collection
            .iter()
            .chain(path)
            .cloned()
            .collect::<Vec<_>>()
            .join("/"),
        mapping::JoinKeyLeft::Computed(id) => format!("computed key {id}"),
    };
    let right = match source {
        mapping::JoinSource::Collection(source) => source
            .collection()
            .iter()
            .chain(key.right_path())
            .cloned()
            .collect::<Vec<_>>()
            .join("/"),
        mapping::JoinSource::Computed(computed) => format!("computed key {}", computed.id()),
    };
    format!("{left} = {right}")
}

/// Lines describing a join plan with a computed key source, which the editor
/// shows read-only until authoring supports computed keys.
pub(crate) fn computed_join_lines(
    id: mapping::JoinId,
    plan: &mapping::JoinPlan,
) -> Option<Vec<String>> {
    plan.computed_source()?;
    let mut lines = vec![join_summary(id, plan)];
    lines.extend(
        plan.sources()
            .enumerate()
            .map(|(index, source)| format!("input {}: {}", index + 1, join_source_label(source))),
    );
    for (source, conditions) in plan.stages() {
        lines.extend(
            conditions
                .iter()
                .map(|condition| join_condition_label(source, condition)),
        );
    }
    Some(lines)
}

pub(super) fn show_inner_join(ui: &mut Ui, id: mapping::JoinId, plan: &mapping::JoinPlan) {
    ui.horizontal(|ui| {
        ui.label("Iteration");
        ui.label(join_summary(id, plan));
    });
    for (index, source) in plan.sources().enumerate() {
        let collection = join_source_label(source);
        ui.horizontal(|ui| {
            ui.label(format!("Input {}", index + 1));
            ui.monospace(collection);
        });
    }
    for (source, conditions) in plan.stages() {
        for condition in conditions.iter() {
            ui.horizontal(|ui| {
                ui.label("Equal keys");
                ui.monospace(join_condition_label(source, condition));
            });
        }
    }
}

/// The saved child renames of an owned selector's mixed-content construction.
pub(super) fn owned_mixed_construction_label(
    elements: &[mapping::XmlMixedContentElement],
) -> String {
    format!(
        "XML mixed content: {}",
        elements
            .iter()
            .map(|element| format!("{} → {}", element.source, element.target))
            .collect::<Vec<_>>()
            .join(", ")
    )
}
