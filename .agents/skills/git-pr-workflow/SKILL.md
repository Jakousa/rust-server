---
name: git-pr-workflow
description: >-
  Standard Git branching, conventional commit, Pull Request creation, and
  squash auto-merge workflow. Use when creating feature branches, committing
  changes, opening PRs, or checking CI status.
---

# Git & Pull Request Workflow

`main` is protected and requires a Pull Request with green CI checks. **Never commit or push directly to `main`.**

## 1. Branch Naming

Create a dedicated branch from `main`:

- `feat/<change-name>` — new features or OpenSpec changes
- `fix/<issue-or-bug>` — bug fixes
- `chore/<topic>` — tooling, docs, or maintenance

## 2. Pre-Push Verification

Run all applicable checks from [`quality-gates`](../quality-gates/SKILL.md) before committing and pushing.

## 3. Conventional Commits

Stage and commit changes using conventional commit prefixes (`feat`, `fix`, `chore`, `refactor`, `docs`, `test`):

```bash
git add -A
git commit -m "feat(<scope>): <concise summary>"
```

## 4. Push & Create PR

```bash
git push -u origin <branch>
gh pr create --title "feat(<scope>): <concise summary>" --body "<summary and verification results>" --base main
```

## 5. Enable Auto-Merge & Verify CI

Enable squash auto-merge and monitor CI status:

```bash
gh pr merge <pr_number> --auto --squash
gh pr checks <pr_number>
```
