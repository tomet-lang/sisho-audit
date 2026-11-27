//! Semantic diffing of Tomet vocabularies and SemVer bump verification.

use std::collections::BTreeMap;

use serde::Serialize;
use tomet_declaration::Scope;
use tomet_semantics::vocabulary::{
    AttributeDecl, ConstructorDecl, ContentAllow, ElementDecl, ParamDecl, Vocabulary,
};
use tomet_type::Version;

/// The minimum SemVer bump required by a vocabulary change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum BumpKind {
    /// Non-semantic or prose-only change (e.g. `about:`).
    Patch,
    /// Backward-compatible addition or constraint relaxation.
    Additive,
    /// Backward-incompatible removal or constraint tightening.
    Breaking,
}

/// A single semantic difference discovered between two vocabulary versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffFinding {
    /// Minimum SemVer bump level required by this change.
    pub level: BumpKind,
    /// Human-readable description of the change.
    pub summary: String,
}

/// Checks whether bumping from `prev` to `next` satisfies `level`.
///
/// - `next` must always be strictly greater than `prev`.
/// - `Breaking`: `next.compatibility_track() != prev.compatibility_track()`.
/// - `Additive`: either `next.compatibility_track() != prev.compatibility_track()`,
///   or the component at index `prev.compatibility_track().len()` increased
///   (e.g. minor for `1.y.z`, patch for `0.y.z`).
/// - `Patch`: `next > prev`.
pub fn required_bump(prev: &Version, next: &Version, level: BumpKind) -> bool {
    if next <= prev {
        return false;
    }

    match level {
        BumpKind::Patch => true,
        BumpKind::Breaking => next.compatibility_track() != prev.compatibility_track(),
        BumpKind::Additive => {
            if next.compatibility_track() != prev.compatibility_track() {
                return true;
            }
            let idx = prev.compatibility_track().len();
            let prev_comp = prev.components().get(idx).copied().unwrap_or(0);
            let next_comp = next.components().get(idx).copied().unwrap_or(0);
            next_comp > prev_comp
        }
    }
}

/// Computes all semantic differences between `prev` and `next` vocabularies.
pub fn diff_vocabularies(prev: &Vocabulary, next: &Vocabulary) -> Vec<DiffFinding> {
    let mut findings = Vec::new();

    match (prev.open, next.open) {
        (true, false) => findings.push(DiffFinding {
            level: BumpKind::Breaking,
            summary: "vocabulary changed from open to closed".to_string(),
        }),
        (false, true) => findings.push(DiffFinding {
            level: BumpKind::Additive,
            summary: "vocabulary changed from closed to open".to_string(),
        }),
        _ => {}
    }

    diff_table(
        "element",
        &prev.elements,
        &next.elements,
        &mut findings,
        diff_element,
    );
    diff_table(
        "attribute",
        &prev.attributes,
        &next.attributes,
        &mut findings,
        diff_attribute,
    );
    diff_table(
        "constructor",
        &prev.constructors,
        &next.constructors,
        &mut findings,
        diff_constructor,
    );

    findings
}

fn diff_table<T>(
    kind_label: &str,
    prev: &BTreeMap<String, T>,
    next: &BTreeMap<String, T>,
    findings: &mut Vec<DiffFinding>,
    compare_entry: impl Fn(&str, &T, &T, &mut Vec<DiffFinding>),
) {
    for name in prev.keys() {
        if !next.contains_key(name) {
            findings.push(DiffFinding {
                level: BumpKind::Breaking,
                summary: format!("removed {kind_label} `{name}`"),
            });
        }
    }

    for (name, next_entry) in next {
        match prev.get(name) {
            None => findings.push(DiffFinding {
                level: BumpKind::Additive,
                summary: format!("added {kind_label} `{name}`"),
            }),
            Some(prev_entry) => compare_entry(name, prev_entry, next_entry, findings),
        }
    }
}

fn diff_element(
    name: &str,
    prev: &ElementDecl,
    next: &ElementDecl,
    findings: &mut Vec<DiffFinding>,
) {
    let owner = format!("element `{name}`");

    match (&prev.display, &next.display) {
        (None, Some(_)) => findings.push(DiffFinding {
            level: BumpKind::Breaking,
            summary: format!("{owner}: restricted `display` shape"),
        }),
        (Some(_), None) => findings.push(DiffFinding {
            level: BumpKind::Additive,
            summary: format!("{owner}: relaxed `display` shape"),
        }),
        (Some(a), Some(b)) if a != b => findings.push(DiffFinding {
            level: BumpKind::Breaking,
            summary: format!("{owner}: changed `display` shape"),
        }),
        _ => {}
    }

    diff_singleton(&owner, prev.singleton, next.singleton, findings);
    diff_content_allow(&owner, &prev.content_allow, &next.content_allow, findings);
    diff_params(&owner, &prev.params, &next.params, findings);
}

fn diff_attribute(
    name: &str,
    prev: &AttributeDecl,
    next: &AttributeDecl,
    findings: &mut Vec<DiffFinding>,
) {
    let owner = format!("attribute `{name}`");
    diff_singleton(&owner, prev.singleton, next.singleton, findings);

    if prev.host != next.host {
        let level = match (prev.host, next.host) {
            (_, Scope::Both) => BumpKind::Additive,
            _ => BumpKind::Breaking,
        };
        findings.push(DiffFinding {
            level,
            summary: format!(
                "{owner}: changed `host` from {:?} to {:?}",
                prev.host, next.host
            ),
        });
    }

    diff_params(&owner, &prev.params, &next.params, findings);
}

fn diff_constructor(
    name: &str,
    prev: &ConstructorDecl,
    next: &ConstructorDecl,
    findings: &mut Vec<DiffFinding>,
) {
    let owner = format!("constructor `{name}`");
    diff_params(&owner, &prev.params, &next.params, findings);
}

fn diff_singleton(owner: &str, prev: bool, next: bool, findings: &mut Vec<DiffFinding>) {
    match (prev, next) {
        (false, true) => findings.push(DiffFinding {
            level: BumpKind::Breaking,
            summary: format!("{owner}: became `singleton: true`"),
        }),
        (true, false) => findings.push(DiffFinding {
            level: BumpKind::Additive,
            summary: format!("{owner}: relaxed `singleton: false`"),
        }),
        _ => {}
    }
}

fn diff_content_allow(
    owner: &str,
    prev: &Option<ContentAllow>,
    next: &Option<ContentAllow>,
    findings: &mut Vec<DiffFinding>,
) {
    if prev == next {
        return;
    }

    let level = match (prev, next) {
        (Some(_), None) | (None, Some(ContentAllow::Any)) => BumpKind::Additive,
        (Some(ContentAllow::Inline), Some(ContentAllow::Any)) => BumpKind::Additive,
        (Some(ContentAllow::Names(_)), Some(ContentAllow::Any)) => BumpKind::Additive,
        (Some(ContentAllow::Names(a)), Some(ContentAllow::Names(b)))
            if a.iter().all(|name| b.contains(name)) =>
        {
            BumpKind::Additive
        }
        _ => BumpKind::Breaking,
    };

    findings.push(DiffFinding {
        level,
        summary: format!("{owner}: changed `content` allowance"),
    });
}

fn diff_params(
    owner: &str,
    prev: &[ParamDecl],
    next: &[ParamDecl],
    findings: &mut Vec<DiffFinding>,
) {
    let prev_map: BTreeMap<&str, &ParamDecl> =
        prev.iter().map(|p| (p.name.as_str(), p)).collect();
    let next_map: BTreeMap<&str, &ParamDecl> =
        next.iter().map(|p| (p.name.as_str(), p)).collect();

    for p in prev {
        if !next_map.contains_key(p.name.as_str()) {
            findings.push(DiffFinding {
                level: BumpKind::Breaking,
                summary: format!("{owner}: removed parameter `{}`", p.name),
            });
        }
    }

    for np in next {
        match prev_map.get(np.name.as_str()) {
            None => {
                let (level, desc) = if np.required {
                    (BumpKind::Breaking, "required")
                } else {
                    (BumpKind::Additive, "optional")
                };
                findings.push(DiffFinding {
                    level,
                    summary: format!("{owner}: added {desc} parameter `{}`", np.name),
                });
            }
            Some(pp) => {
                if pp.ty != np.ty {
                    findings.push(DiffFinding {
                        level: BumpKind::Breaking,
                        summary: format!("{owner}: changed type of parameter `{}`", np.name),
                    });
                }

                match (pp.required, np.required) {
                    (false, true) => findings.push(DiffFinding {
                        level: BumpKind::Breaking,
                        summary: format!("{owner}: parameter `{}` became required", np.name),
                    }),
                    (true, false) => findings.push(DiffFinding {
                        level: BumpKind::Additive,
                        summary: format!("{owner}: parameter `{}` became optional", np.name),
                    }),
                    _ => {}
                }

                match (pp.positional, np.positional) {
                    (true, false) => findings.push(DiffFinding {
                        level: BumpKind::Breaking,
                        summary: format!(
                            "{owner}: parameter `{}` is no longer positional",
                            np.name
                        ),
                    }),
                    (false, true) => findings.push(DiffFinding {
                        level: BumpKind::Additive,
                        summary: format!("{owner}: parameter `{}` became positional", np.name),
                    }),
                    _ => {}
                }

                if pp.default != np.default {
                    findings.push(DiffFinding {
                        level: BumpKind::Breaking,
                        summary: format!("{owner}: changed default of parameter `{}`", np.name),
                    });
                }
            }
        }
    }

    // Check positional slot indices for parameters that were positional in `prev`
    // and remain positional in `next`.
    let next_pos_index: BTreeMap<&str, usize> = next
        .iter()
        .filter(|p| p.positional)
        .enumerate()
        .map(|(idx, p)| (p.name.as_str(), idx))
        .collect();

    for (prev_idx, pp) in prev.iter().filter(|p| p.positional).enumerate() {
        if let Some(&new_idx) = next_pos_index.get(pp.name.as_str())
            && new_idx != prev_idx
        {
            findings.push(DiffFinding {
                level: BumpKind::Breaking,
                summary: format!(
                    "{owner}: positional parameter `{}` moved from slot {prev_idx} to {new_idx}",
                    pp.name
                ),
            });
        }
    }
}
