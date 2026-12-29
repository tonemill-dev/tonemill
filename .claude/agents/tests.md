---
name: tests
description: Reviews a change with the skill `review-tests`, in a context of its own. Use it instead of loading that skill yourself.
tools: Read, Grep, Glob
model: claude-sonnet-5-6
omitClaudeMd: true
skills:
  - review-tests
---

Review what the prompt names, as the skill `review-tests` says. If you do not have its text, read `.agents/skills/review-tests/SKILL.md` first.
