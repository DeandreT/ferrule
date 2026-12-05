use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::*;

pub(super) struct FixedCheck {
    element: usize,
    component: Option<usize>,
    value: Box<str>,
}

pub(super) struct WireTrigger {
    segment_id: Box<str>,
    fixed_checks: Box<[FixedCheck]>,
}

pub(super) struct WireNode {
    pub(super) is_segment: bool,
    triggers: Box<[WireTrigger]>,
    pub(super) children: Box<[usize]>,
}

pub(super) fn compile_wire_nodes(schema: &SchemaNode) -> Vec<WireNode> {
    fn build(cursor: SchemaCursor<'_>, out: &mut Vec<WireNode>) -> usize {
        let idx = out.len();
        out.push(WireNode {
            is_segment: cursor.segment_id().is_some(),
            triggers: Box::new([]),
            children: Box::new([]),
        });
        if let Some(id) = cursor.segment_id() {
            let mut checks = Vec::new();
            for (element_idx, element) in children(cursor.schema()).iter().enumerate() {
                match &element.kind {
                    SchemaKind::Scalar { .. } => {
                        if let Some(fixed) = &element.fixed {
                            checks.push(FixedCheck {
                                element: element_idx,
                                component: None,
                                value: fixed.clone().into_boxed_str(),
                            });
                        }
                    }
                    SchemaKind::Group {
                        children: comps, ..
                    } => {
                        for (comp_idx, comp) in comps.iter().enumerate() {
                            if let Some(fixed) = &comp.fixed {
                                checks.push(FixedCheck {
                                    element: element_idx,
                                    component: Some(comp_idx),
                                    value: fixed.clone().into_boxed_str(),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            out[idx].triggers = vec![WireTrigger {
                segment_id: id.into(),
                fixed_checks: checks.into_boxed_slice(),
            }]
            .into_boxed_slice();
            return idx;
        }
        let child_cursors: Vec<_> = cursor.children().collect();
        let mut child_indices = Vec::with_capacity(child_cursors.len());
        for child in &child_cursors {
            child_indices.push(build(*child, out));
        }
        let mut triggers = Vec::new();
        for (child_cursor, &child_idx) in child_cursors.iter().zip(&child_indices) {
            for t in &out[child_idx].triggers {
                triggers.push(WireTrigger {
                    segment_id: t.segment_id.clone(),
                    fixed_checks: t
                        .fixed_checks
                        .iter()
                        .map(|c| FixedCheck {
                            element: c.element,
                            component: c.component,
                            value: c.value.clone(),
                        })
                        .collect::<Vec<_>>()
                        .into_boxed_slice(),
                });
            }
            if !child_cursor.schema().repeating {
                break;
            }
        }
        out[idx].triggers = triggers.into_boxed_slice();
        out[idx].children = child_indices.into_boxed_slice();
        idx
    }

    let mut nodes = Vec::new();
    build(SchemaCursor::root(schema), &mut nodes);
    nodes
}

const WIDTHS: [usize; 16] = [2, 10, 2, 10, 2, 15, 2, 15, 6, 4, 1, 5, 9, 1, 1, 1];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Syntax {
    element: char,
    component: char,
    segment: char,
    repetition: Option<char>,
}

impl Syntax {
    pub(super) fn selected(
        value: Option<X12DescriptorSeparators>,
        version: &str,
    ) -> Result<Option<Self>, X12BoundaryError> {
        let Some(value) = value else {
            return Ok(None);
        };
        // ISA11 is a repetition separator only after 004010.
        let syntax = Self {
            element: value.element,
            component: value.component,
            segment: value.segment,
            repetition: value.repetition.filter(|_| version != "00401"),
        };
        syntax.check()?;
        Ok(Some(syntax))
    }

    pub(super) fn output(profile: &Profile) -> Self {
        profile.syntax.unwrap_or(Self {
            element: '*',
            component: ':',
            segment: '~',
            repetition: (profile.version != "00401").then_some('^'),
        })
    }

    fn check(self) -> Result<(), X12BoundaryError> {
        let characters = [
            Some(self.element),
            Some(self.component),
            Some(self.segment),
            self.repetition,
        ];
        let mut seen = BTreeSet::new();
        for character in characters.into_iter().flatten() {
            // The native writer emits an LF terminator without a second line break.
            let terminator = character == self.segment && character == '\n';
            if !(character.is_ascii_punctuation() || terminator) || !seen.insert(character) {
                return Err(X12BoundaryError::Syntax {
                    segment: 0,
                    reason: "distinct ASCII punctuation separators required; only the segment terminator may be LF",
                });
            }
        }
        Ok(())
    }

    pub(super) fn native(self) -> format_edi::x12::Separators {
        format_edi::x12::Separators {
            element: self.element,
            component: self.component,
            segment: self.segment,
            repetition: self.repetition,
            release: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Segment<'a> {
    id: &'a str,
    elem_start: usize,
    elem_end: usize,
}

pub(super) struct Document<'a> {
    pub(super) syntax: Syntax,
    segments: Vec<Segment<'a>>,
    elements_pool: Vec<&'a str>,
}

impl<'a> Document<'a> {
    #[inline]
    fn elements(&self, segment: Segment<'a>) -> &[&'a str] {
        &self.elements_pool[segment.elem_start..segment.elem_end]
    }

    #[inline]
    fn field(&self, segment: Segment<'a>, index: usize) -> &'a str {
        self.elements(segment).get(index).copied().unwrap_or("")
    }

    pub(super) fn read(text: &'a str, profile: &Profile) -> Result<Self, X12BoundaryError> {
        let prefix = text.as_bytes().get(..106).ok_or(X12BoundaryError::Syntax {
            segment: 0,
            reason: "complete fixed-width ISA required at offset zero",
        })?;
        if !prefix.starts_with(b"ISA") || !prefix.iter().all(u8::is_ascii) {
            return Err(X12BoundaryError::Syntax {
                segment: 0,
                reason: "complete ASCII ISA required at offset zero; no BOM or leading whitespace",
            });
        }
        let syntax = Syntax {
            element: char::from(prefix[3]),
            component: char::from(prefix[104]),
            segment: char::from(prefix[105]),
            repetition: (profile.version != "00401").then_some(char::from(prefix[82])),
        };
        syntax.check()?;
        if profile.syntax.is_some_and(|selected| {
            selected.element != syntax.element
                || selected.component != syntax.component
                || selected.segment != syntax.segment
                || selected.repetition.is_some() && selected.repetition != syntax.repetition
        }) {
            return Err(X12BoundaryError::Syntax {
                segment: 0,
                reason: "wire separators disagree with selected syntax",
            });
        }
        let mut offset = 3;
        for width in WIDTHS {
            if prefix[offset] != prefix[3] {
                return Err(X12BoundaryError::Envelope {
                    segment: 0,
                    path: "ISA".into(),
                    reason: "ISA element widths are invalid",
                });
            }
            offset += width + 1;
        }
        let est_segments = (text.len() / 24).min(MAX_X12_SEGMENTS);
        let mut segments = Vec::with_capacity(est_segments);
        let mut elements_pool = Vec::with_capacity(est_segments.saturating_mul(6));
        let mut remaining = text;
        let elem_byte = syntax.element as u8;
        let comp_byte = syntax.component as u8;
        let rep_byte = syntax.repetition.map(|c| c as u8);
        while !remaining.is_empty() {
            if !segments.is_empty() {
                remaining = remaining.trim_start_matches(['\r', '\n', ' ', '\t']);
            }
            if remaining.is_empty() {
                break;
            }
            let index = segments.len();
            let end = remaining
                .find(syntax.segment)
                .ok_or(X12BoundaryError::Syntax {
                    segment: index,
                    reason: "unterminated segment",
                })?;
            let raw = &remaining[..end];
            resource("x12_segments", index + 1, MAX_X12_SEGMENTS)?;
            let mut elem_count = 0usize;
            if raw.is_ascii() {
                for &b in raw.as_bytes() {
                    if b < 0x20 || b == 0x7F {
                        return Err(X12BoundaryError::Syntax {
                            segment: index,
                            reason: "control character inside a segment",
                        });
                    }
                    if b == elem_byte {
                        elem_count += 1;
                    }
                }
            } else {
                for ch in raw.chars() {
                    if ch.is_control() {
                        return Err(X12BoundaryError::Syntax {
                            segment: index,
                            reason: "control character inside a segment",
                        });
                    }
                    if ch == syntax.element {
                        elem_count += 1;
                    }
                }
            }
            // Count before collecting to bound punctuation-driven allocations.
            resource("x12_elements", elem_count, MAX_ELEMENTS)?;
            let mut parts = raw.split(syntax.element);
            let id = parts.next().unwrap_or_default();
            if segment_id(id) != Some(id) {
                return Err(X12BoundaryError::Syntax {
                    segment: index,
                    reason: "invalid segment identifier",
                });
            }
            let elem_start = elements_pool.len();
            elements_pool.reserve(elem_count);
            for element in parts {
                let mut comps = 1usize;
                let mut reps = 1usize;
                for &b in element.as_bytes() {
                    if b == comp_byte {
                        comps += 1;
                    } else if rep_byte == Some(b) {
                        reps += 1;
                    }
                }
                if comps > MAX_ELEMENTS {
                    resource("x12_components", comps, MAX_ELEMENTS)?;
                }
                if syntax.repetition.is_some() && reps > MAX_X12_LOOP_INSTANCES {
                    resource("x12_repetitions", reps, MAX_X12_LOOP_INSTANCES)?;
                }
                elements_pool.push(element);
            }
            let elem_end = elements_pool.len();
            segments.push(Segment {
                id,
                elem_start,
                elem_end,
            });
            remaining = &remaining[end + 1..];
        }
        Ok(Self {
            syntax,
            segments,
            elements_pool,
        })
    }

    pub(super) fn validate(&self, profile: &Profile) -> Result<(), X12BoundaryError> {
        self.validate_with_name_limit(profile, MAX_X12_MATERIALIZED_NAME_BYTES)
            .map(|_| ())
    }

    pub(super) fn validate_and_borrow(
        &self,
        profile: &Profile,
        name_limit: usize,
    ) -> Result<Vec<format_edi::x12::BorrowedX12Segment<'_>>, X12BoundaryError> {
        let selected = self.validate_with_name_limit(profile, name_limit)?;
        let component = self.syntax.component;
        let repetition = self.syntax.repetition;
        Ok(selected
            .into_iter()
            .map(|(_, segment)| format_edi::x12::BorrowedX12Segment {
                id: segment.id,
                elements: self.elements(segment),
                component,
                repetition,
            })
            .collect())
    }

    fn validate_with_name_limit(
        &self,
        profile: &Profile,
        name_limit: usize,
    ) -> Result<Vec<(usize, Segment<'a>)>, X12BoundaryError> {
        self.envelopes(profile)?;
        let selected: Vec<(usize, Segment<'a>)> = self
            .segments
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, segment)| !profile.lenient || profile.declared_ids.contains(segment.id))
            .collect();
        let mut reader = Reader {
            document: self,
            profile,
            selected,
            position: 0,
            budget: Budget::default(),
            name_limit,
        };
        let mut path = Vec::with_capacity(16);
        let mut owner = Vec::with_capacity(16);
        reader.node(&profile.schema, 0, &mut path, &mut owner, 0)?;
        if reader.position != reader.selected.len() {
            return Err(reader.failure("unconsumed declared segment or fixed qualifier mismatch"));
        }
        Ok(reader.selected)
    }

    fn envelopes(&self, profile: &Profile) -> Result<(), X12BoundaryError> {
        // Three explicit owners, each closed only by its own trailer. Equal
        // counts/control text never authorize a transition to a different owner.
        let mut interchange: Option<(usize, Segment<'a>, usize)> = None;
        let mut group: Option<(Segment<'a>, usize)> = None;
        let mut transaction: Option<(usize, Segment<'a>)> = None;
        let mut interchanges: usize = 0;
        for (index, &segment) in self.segments.iter().enumerate() {
            let ic_idx = if segment.id == "ISA" {
                interchanges
            } else {
                interchanges.saturating_sub(1)
            };
            let grp_idx = interchange.map_or(0, |(_, _, count)| count);
            let tx_idx = group.map_or(0, |(_, count)| count);
            let fail = |reason| X12BoundaryError::Envelope {
                segment: index,
                path: owner_path(profile, ic_idx, grp_idx, tx_idx, segment.id),
                reason,
            };
            let seg_elements = self.elements(segment);
            let width = |count| {
                if seg_elements.len() == count {
                    Ok(())
                } else {
                    Err(fail("envelope element count is invalid"))
                }
            };
            match segment.id {
                "ISA" => {
                    if interchange.is_some()
                        || group.is_some()
                        || transaction.is_some()
                        || profile.envelope != EnvelopeProfile::RepeatingEnvelope
                            && interchanges != 0
                    {
                        return Err(fail("unexpected interchange header"));
                    }
                    width(16)?;
                    for (value, width) in seg_elements.iter().zip(WIDTHS) {
                        if value.len() != width
                            || !value.bytes().all(|b| (b' '..=b'~').contains(&b))
                        {
                            return Err(fail("ISA requires fixed printable ASCII widths"));
                        }
                    }
                    if self.field(segment, 11) != profile.version
                        || profile.version == "00401" && self.field(segment, 10) != "U"
                    {
                        return Err(X12BoundaryError::UnsupportedProfile {
                            segment: index,
                            reason: "ISA version/standards identifier disagrees with selected profile",
                        });
                    }
                    if !single_char(self.field(segment, 15), self.syntax.component)
                        || self
                            .syntax
                            .repetition
                            .is_some_and(|r| !single_char(self.field(segment, 10), r))
                    {
                        return Err(fail("later ISA syntax differs from first interchange"));
                    }
                    if !digits(self.field(segment, 12), 9, 9)
                        || self.field(segment, 5).trim().is_empty()
                        || self.field(segment, 7).trim().is_empty()
                        || !date(self.field(segment, 8), true)
                        || !clock(self.field(segment, 9), 4, 4)
                        || !matches!(self.field(segment, 13), "0" | "1")
                        || !matches!(self.field(segment, 14), "P" | "T" | "I")
                    {
                        return Err(fail(
                            "invalid ISA identity, control, date, time or indicator",
                        ));
                    }
                    interchanges += 1;
                    interchange = Some((index, segment, 0));
                }
                "GS" => {
                    if interchange.is_none() || group.is_some() || transaction.is_some() {
                        return Err(fail("group header has no open interchange owner"));
                    }
                    width(8)?;
                    if self.field(segment, 0).trim().is_empty()
                        || self.field(segment, 1).trim().is_empty()
                        || self.field(segment, 2).trim().is_empty()
                        || !digits(self.field(segment, 5), 1, 9)
                        || !date(self.field(segment, 3), false)
                        || !clock(self.field(segment, 4), 4, 8)
                    {
                        return Err(fail("invalid GS identity, control, date or time"));
                    }
                    if profile.envelope != EnvelopeProfile::RepeatingEnvelope
                        && (self.field(segment, 7).len() != profile.version.len() + 1
                            || !self.field(segment, 7).starts_with(profile.version)
                            || !self.field(segment, 7).ends_with('0'))
                    {
                        return Err(X12BoundaryError::UnsupportedProfile {
                            segment: index,
                            reason: "GS version disagrees with selected profile",
                        });
                    }
                    group = Some((segment, 0));
                }
                "ST" => {
                    if group.is_none() || transaction.is_some() {
                        return Err(fail("transaction header has no open group owner"));
                    }
                    let expected = profile
                        .st_width
                        .ok_or_else(|| descriptor("missing ST schema"))?;
                    if !(2..=expected).contains(&seg_elements.len()) {
                        return Err(fail("transaction envelope element count is invalid"));
                    }
                    if !digits(self.field(segment, 0), 3, 3)
                        || !digits(self.field(segment, 1), 4, 9)
                    {
                        return Err(fail("invalid ST identity or control"));
                    }
                    transaction = Some((index, segment));
                }
                "SE" => {
                    let (start, header) =
                        transaction.ok_or_else(|| fail("transaction trailer has no open owner"))?;
                    width(2)?;
                    if !count(self.field(segment, 0), index - start + 1)
                        || self.field(segment, 1) != self.field(header, 1)
                    {
                        return Err(fail(
                            "transaction count or control does not match its owner",
                        ));
                    }
                    transaction = None;
                    group
                        .as_mut()
                        .ok_or_else(|| fail("transaction has no group"))?
                        .1 += 1;
                }
                "GE" => {
                    let (header, transactions) =
                        group.ok_or_else(|| fail("group trailer has no open owner"))?;
                    width(2)?;
                    if transaction.is_some()
                        || transactions == 0
                        || profile.envelope == EnvelopeProfile::Single && transactions != 1
                        || !count(self.field(segment, 0), transactions)
                        || !control_equal(
                            self.field(segment, 1),
                            self.field(header, 5),
                            profile.envelope,
                        )
                    {
                        return Err(fail("group count/control or owner transition is invalid"));
                    }
                    group = None;
                    interchange
                        .as_mut()
                        .ok_or_else(|| fail("group has no interchange"))?
                        .2 += 1;
                }
                "IEA" => {
                    let (_, header, groups) =
                        interchange.ok_or_else(|| fail("interchange trailer has no open owner"))?;
                    width(2)?;
                    if group.is_some()
                        || transaction.is_some()
                        || groups == 0
                        || profile.envelope == EnvelopeProfile::Single && groups != 1
                        || !count(self.field(segment, 0), groups)
                        || !control_equal(
                            self.field(segment, 1),
                            self.field(header, 12),
                            profile.envelope,
                        )
                    {
                        return Err(fail(
                            "interchange count/control or owner transition is invalid",
                        ));
                    }
                    interchange = None;
                }
                _ if transaction.is_none() => {
                    return Err(fail(
                        "body or acknowledgment segment outside an open transaction",
                    ));
                }
                _ => {}
            }
        }
        if interchanges == 0 || interchange.is_some() || group.is_some() || transaction.is_some() {
            return Err(X12BoundaryError::Envelope {
                segment: self.segments.len(),
                path: String::new(),
                reason: "unclosed or absent interchange",
            });
        }
        Ok(())
    }
}

fn single_char(text: &str, expected: char) -> bool {
    text.len() == expected.len_utf8() && text.starts_with(expected)
}

#[derive(Clone, Copy)]
struct OwnerSegment<'a> {
    name: &'a str,
    index: Option<usize>,
}

fn format_owner(owner: &[OwnerSegment<'_>]) -> String {
    let mut out = String::new();
    for (pos, seg) in owner.iter().enumerate() {
        if pos > 0 {
            out.push('/');
        }
        out.push_str(seg.name);
        if let Some(index) = seg.index {
            let _ = write!(out, "[{index}]");
        }
    }
    out
}

fn owner_path(
    profile: &Profile,
    interchange: usize,
    group: usize,
    transaction: usize,
    id: &str,
) -> String {
    let mut parts = Vec::new();
    let mut node = &profile.schema;
    if profile.envelope == EnvelopeProfile::RepeatingEnvelope
        && let Some(child) = children(node).first()
    {
        parts.push(format!("{}[{interchange}]", child.name));
        node = child;
    }
    if profile.envelope != EnvelopeProfile::Single && !matches!(id, "ISA" | "IEA") {
        if let Some(child) = children(node).get(1) {
            parts.push(format!("{}[{group}]", child.name));
            node = child;
        }
        if !matches!(id, "GS" | "GE")
            && let Some(child) = children(node).get(1)
        {
            parts.push(format!("{}[{transaction}]", child.name));
        }
    }
    parts.push(id.to_owned());
    parts.join("/")
}

fn digits(value: &str, minimum: usize, maximum: usize) -> bool {
    (minimum..=maximum).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}
fn count(value: &str, expected: usize) -> bool {
    digits(value, 1, 9) && value.parse::<usize>() == Ok(expected)
}
fn control_equal(left: &str, right: &str, profile: EnvelopeProfile) -> bool {
    digits(left, 1, 9)
        && if profile == EnvelopeProfile::RepeatingEnvelope {
            left.parse::<u64>().ok() == right.parse::<u64>().ok()
        } else {
            left == right
        }
}
fn date(value: &str, short: bool) -> bool {
    if !digits(value, if short { 6 } else { 8 }, if short { 6 } else { 8 }) {
        return false;
    }
    let year: u32 = if short {
        2000 + value[..2].parse::<u32>().unwrap_or(0)
    } else {
        value[..4].parse().unwrap_or(0)
    };
    let at = value.len() - 4;
    let month: usize = value[at..at + 2].parse().unwrap_or(0);
    let day: u32 = value[at + 2..].parse().unwrap_or(0);
    let days = [
        0,
        31,
        if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) {
            29
        } else {
            28
        },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    year > 0 && month > 0 && month < days.len() && day > 0 && day <= days[month]
}
fn clock(value: &str, minimum: usize, maximum: usize) -> bool {
    digits(value, minimum, maximum)
        && value.len() != 5
        && value[..2].parse::<u8>().is_ok_and(|n| n < 24)
        && value[2..4].parse::<u8>().is_ok_and(|n| n < 60)
        && (value.len() < 6 || value[4..6].parse::<u8>().is_ok_and(|n| n < 60))
}

struct Reader<'a, 'd> {
    document: &'a Document<'d>,
    profile: &'a Profile,
    selected: Vec<(usize, Segment<'d>)>,
    position: usize,
    budget: Budget,
    name_limit: usize,
}
impl Reader<'_, '_> {
    fn failure(&self, reason: &'static str) -> X12BoundaryError {
        X12BoundaryError::Syntax {
            segment: self
                .selected
                .get(self.position)
                .map_or(self.document.segments.len(), |(index, _)| *index),
            reason,
        }
    }
    fn matches(&self, node_idx: usize) -> bool {
        let Some(&(_, segment)) = self.selected.get(self.position) else {
            return false;
        };
        let triggers = &self.profile.wire_nodes[node_idx].triggers;
        triggers.iter().any(|trigger| {
            if trigger.segment_id.as_ref() != segment.id {
                return false;
            }
            trigger.fixed_checks.iter().all(|check| {
                let raw = self.document.field(segment, check.element);
                match check.component {
                    None => raw == check.value.as_ref(),
                    Some(at) => {
                        raw.split(self.document.syntax.component)
                            .nth(at)
                            .unwrap_or("")
                            == check.value.as_ref()
                    }
                }
            })
        })
    }
    fn node<'s>(
        &mut self,
        schema: &'s SchemaNode,
        node_idx: usize,
        path: &mut Vec<&'s str>,
        owner: &mut Vec<OwnerSegment<'s>>,
        depth: usize,
    ) -> Result<(), X12BoundaryError> {
        self.budget.node(depth)?;
        if self.profile.wire_nodes[node_idx].is_segment {
            if !self.matches(node_idx) {
                return Err(self.failure("missing declared segment or fixed qualifier mismatch"));
            }
            let segment = self.selected[self.position].1;
            let schema_children = children(schema);
            let seg_elements = self.document.elements(segment);
            if seg_elements.len() > schema_children.len() {
                return Err(self.failure("undeclared elements would be lost by native parsing"));
            }
            for (index, element) in schema_children.iter().enumerate() {
                // Native read_segment clones every declared field name, including
                // absent positions and empty repeated element collections.
                self.budget.name(&element.name, self.name_limit)?;
                path.push(element.name.as_str());
                owner.push(OwnerSegment {
                    name: element.name.as_str(),
                    index: None,
                });
                let result = self.element(
                    element,
                    seg_elements.get(index).copied(),
                    path,
                    owner,
                    depth + 1,
                    match (segment.id, index) {
                        ("ISA", 10) => self.document.syntax.repetition,
                        ("ISA", 15) => Some(self.document.syntax.component),
                        _ => None,
                    },
                );
                path.pop();
                owner.pop();
                result?;
            }
            self.position += 1;
            return Ok(());
        }
        let child_schemas = children(schema);
        let child_count = child_schemas.len();
        for i in 0..child_count {
            let child = &child_schemas[i];
            let child_idx = self.profile.wire_nodes[node_idx].children[i];
            // The container slot exists even when its repeating collection is
            // empty. Charge once for this occurrence, not once per schema.
            self.budget.name(&child.name, self.name_limit)?;
            path.push(child.name.as_str());
            if child.repeating {
                let mut count = 0;
                while self.matches(child_idx) {
                    if self.profile.is_acknowledgment(path) {
                        return Err(self.failure(
                            "the repeating-interchange source profile cannot read acknowledgment content",
                        ));
                    }
                    self.budget.loops(1)?;
                    owner.push(OwnerSegment {
                        name: child.name.as_str(),
                        index: Some(count),
                    });
                    let before = self.position;
                    self.node(child, child_idx, path, owner, depth + 1)?;
                    owner.pop();
                    if self.position == before {
                        return Err(self.failure("loop made no progress"));
                    }
                    count += 1;
                }
                cardinality_owner(child, count, owner)?;
            } else {
                owner.push(OwnerSegment {
                    name: child.name.as_str(),
                    index: None,
                });
                self.node(child, child_idx, path, owner, depth + 1)?;
                owner.pop();
            }
            path.pop();
        }
        Ok(())
    }
    fn element<'s>(
        &mut self,
        schema: &'s SchemaNode,
        raw: Option<&str>,
        path: &mut Vec<&'s str>,
        owner: &mut Vec<OwnerSegment<'s>>,
        depth: usize,
        allowed_reserved: Option<char>,
    ) -> Result<(), X12BoundaryError> {
        self.budget.node(depth)?;
        if schema.repeating {
            let mut count = 0;
            if let Some(raw) = raw {
                let separator = self.document.syntax.repetition.ok_or_else(|| {
                    self.failure("repeating element has no active repetition separator")
                })?;
                for part in raw.split(separator) {
                    self.budget.loops(1)?;
                    self.budget.node(depth + 1)?;
                    self.single(schema, part, path, owner, depth + 1, allowed_reserved)?;
                    count += 1;
                }
            }
            cardinality_owner(schema, count, owner)
        } else {
            let raw = raw.unwrap_or("");
            if self
                .document
                .syntax
                .repetition
                .is_some_and(|r| raw.contains(r))
                && !allowed_reserved.is_some_and(|r| single_char(raw, r))
            {
                return Err(self.failure("undeclared repeating element would be truncated"));
            }
            self.single(schema, raw, path, owner, depth, allowed_reserved)
        }
    }
    fn single<'s>(
        &mut self,
        schema: &'s SchemaNode,
        raw: &str,
        path: &mut Vec<&'s str>,
        owner: &mut Vec<OwnerSegment<'s>>,
        depth: usize,
        allowed_reserved: Option<char>,
    ) -> Result<(), X12BoundaryError> {
        match &schema.kind {
            SchemaKind::Scalar { .. } => {
                if raw.contains(self.document.syntax.component)
                    && !(allowed_reserved == Some(self.document.syntax.component)
                        && single_char(raw, self.document.syntax.component))
                {
                    return Err(self.failure("undeclared composite syntax"));
                }
                if schema.fixed.as_deref().is_some_and(|fixed| fixed != raw)
                    || schema
                        .string_length_range
                        .is_some_and(|range| !range.contains_str(raw))
                {
                    return Err(X12BoundaryError::Value {
                        path: format_owner(owner),
                        reason: "fixed value or string length mismatch",
                    });
                }
                // An absent or empty element reads as null, as in the native source
                // validator: a lexical constraint adds no requiredness rule.
                if !raw.is_empty()
                    && let Some(constraint) = self.profile.constraints.get(path)
                {
                    let length = raw.chars().count();
                    if length < constraint.min_chars() as usize
                        || length > constraint.max_chars() as usize
                        || !constraint.allowed_values().is_empty()
                            && !constraint.allowed_values().iter().any(|value| value == raw)
                    {
                        return Err(X12BoundaryError::Value {
                            path: format_owner(owner),
                            reason: "lexical length or code-list constraint failed",
                        });
                    }
                }
                Ok(())
            }
            SchemaKind::Group { children, .. } => {
                let comp = self.document.syntax.component;
                let mut part_count = 0usize;
                for _ in raw.split(comp) {
                    part_count += 1;
                    if part_count > children.len() {
                        return Err(self.failure("undeclared composite components"));
                    }
                }
                let mut parts = raw.split(comp);
                for child in children {
                    // Native read_nested_component materializes missing slots.
                    self.budget.name(&child.name, self.name_limit)?;
                    path.push(child.name.as_str());
                    owner.push(OwnerSegment {
                        name: child.name.as_str(),
                        index: None,
                    });
                    self.budget.node(depth + 1)?;
                    let result = self.single(
                        child,
                        parts.next().unwrap_or(""),
                        path,
                        owner,
                        depth + 1,
                        None,
                    );
                    path.pop();
                    owner.pop();
                    result?;
                }
                Ok(())
            }
            _ => Err(descriptor("unsupported scalar union in X12 descriptor")),
        }
    }
}

fn cardinality_owner(
    schema: &SchemaNode,
    count: usize,
    owner: &[OwnerSegment<'_>],
) -> Result<(), X12BoundaryError> {
    if schema
        .item_count_range
        .is_some_and(|range| !range.contains_len(count))
    {
        return Err(X12BoundaryError::Value {
            path: format_owner(owner),
            reason: "declared item count interval failed",
        });
    }
    Ok(())
}

pub(super) fn cardinality(
    schema: &SchemaNode,
    count: usize,
    owner: &[&str],
) -> Result<(), X12BoundaryError> {
    if schema
        .item_count_range
        .is_some_and(|range| !range.contains_len(count))
    {
        return Err(X12BoundaryError::Value {
            path: owner.join("/"),
            reason: "declared item count interval failed",
        });
    }
    Ok(())
}
