---
name: team-review
description: Review a change with all three code reviewers (code-reviewer, code-reviewer-safety, code-reviewer-design), let them check each other's findings, and keep what they agree on. Use ONLY when the owner asks for it (three reviewers / team review / thorough review); otherwise every change is always checked by the single code-reviewer.
---

# Team review (three reviewers, compared)

1. **Scope**: name the change exactly (commit range, or "uncommitted changes"), and what it is meant to do.
2. **Round 1 – independent**: start `code-reviewer`, `code-reviewer-safety` and `code-reviewer-design` **in parallel** with the same scope. They must not see each other's results yet.
3. **Round 2 – compare**: collect all findings into one numbered list (merge duplicates; note who found what). Send the full list to each reviewer (SendMessage to the same agents, so they keep their context) and ask for a verdict per item: `CONFIRM`, `REJECT – reason` or `UNSURE`, checked against the code, plus anything important they now see missing.
4. **Decide**: keep findings confirmed by at least two reviewers, or by one with a concrete failing scenario nobody refuted. Drop rejected ones (say why in one line). Order by severity.
5. **Report to the owner** (German, short): verdict, the kept findings (`file:line` – problem – fix), and how many were dropped. Fix them only if the owner asked for fixes.
