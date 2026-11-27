<!-- Generated from tmtroot/readme.tmt. Edit that, then `tomet export .`. -->

# Tomet Audit

Policy and convention auditor for Tomet repositories: enforces immutability of released vocabularies and blueprints, path/header/version consistency, vocabulary validation, and SemVer compatibility-track bump rules.

## Workspace Layout

- `crates/tomet-audit-core` (`tomet-audit-core`) -- Pure, I/O-free auditing engine and SemVer diff checker. Layer 0.
- `app` (`tomet-audit`) -- CLI binary (`tomet-audit`) with git and filesystem snapshot loaders. Layer 1.

## Usage

```bash
tomet-audit check [path]              # audit working tree against merge-base with origin/main or main
tomet-audit check [path] --base main  # audit against a specific git revision
tomet-audit check [path] --base-dir D # audit against another directory snapshot
tomet-audit check [path] --no-base    # audit only the target tree without base comparison
tomet-audit check [path] --json       # emit machine-readable JSON output
```

Exit codes:

- **`0`**: clean (no findings).
- **`1`**: audit findings detected.
- **`2`**: usage, I/O, or git execution error.

## Building and Testing

```bash
just build
just test
just clippy
just docs-check
```

