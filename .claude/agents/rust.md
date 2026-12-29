---
name: rust
description: Reviews a change with the skill `review-rust`, in a context of its own. Use it instead of loading that skill yourself.
tools: Read, Grep, Glob
model: claude-sonnet-5-6
omitClaudeMd: true
skills:
  - review-rust
---

Review what the prompt names, as the skill `review-rust` says. If you do not have its text, read `.agents/skills/review-rust/SKILL.md` first.
