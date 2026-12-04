<!-- Generated from tmtroot/readme.tmt. Edit that, then `tomet-convert .`. -->

# Sisho Audit

Policy and convention auditor for Tomet repositories (`sisho-audit` / `sisho audit`): enforces immutability of released vocabularies and blueprints, path/header/version consistency, vocabulary validation, and SemVer compatibility-track bump rules.

## Workspace Layout

- `crates/sisho-audit-core` (`sisho-audit-core`) -- Pure, I/O-free auditing engine and SemVer diff checker. Layer 0.
- `app` (`sisho-audit`) -- CLI binary (`sisho-audit`, also invoked as `sisho audit`) with git and filesystem snapshot loaders. Layer 1.

## Usage

Standalone CLI (`sisho-audit`) or Sisho extension (`sisho audit`):

```bash
sisho-audit check [path]              # audit working tree against merge-base with origin/main or main
sisho-audit check [path] --base main  # audit against a specific git revision
sisho-audit check [path] --base-dir D # audit against another directory snapshot
sisho-audit check [path] --no-base    # audit only the target tree without base comparison
sisho-audit check [path] --json       # emit machine-readable JSON output
sisho-audit --sisho-extension-info    # emit Sisho extension metadata JSON and exit 0

sisho audit check [path]              # equivalent invocation via sisho
```

Exit codes:

- **\`0\`**: clean (no findings), or `--sisho-extension-info` succeeded.
- **\`1\`**: audit findings detected.
- **\`2\`**: usage, I/O, or git execution error.

## Building and Testing

```bash
just build
just test
just clippy
just docs-check
nix build
```

