---
name: pair-coding
description: Build a very big and difficult task with two coders (coder-a, coder-b) working in parallel on a planner's split, then cross-review and integrate. Use only for very big / difficult tasks or when the owner asks; normal tasks are coded directly.
---

# Pair coding

1. **Plan**: run `planner` with the task and ask for a **split for two coders**: disjoint file sets, the shared interface (types and signatures), order if one depends on the other. Ask the owner only the questions the plan marks as theirs.
2. **Interface first**: if the interface is new, write it yourself (types, signatures, `todo`-free stubs that compile) and make the project build, so both coders start from the same base.
3. **Code in parallel**: start `coder-a` (core package) and `coder-b` (integration package) at the same time, each with: the plan, its package, the interface, the files it may touch, and "do not commit". If they would touch the same files, run them one after the other instead.
4. **Cross-review**: send each coder the other's report and diff (`git diff -- <their files>`) and ask for a review. Fix confirmed problems (by the coder who owns the file).
5. **Integrate**: run the project's full checks (formatter, linter, all tests). Then one `code-reviewer` pass on the whole change (the three-reviewer team only if the owner asks).
6. Commit as the project requires, update the docs, report to the owner in plain words what to click / run to see it.
