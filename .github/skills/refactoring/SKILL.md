---
name: refactoring
summary: >
  Workflow for safe, incremental refactoring with validation at each step.
description: |
  This skill guides the agent to refactor code in small, validated increments, ensuring correctness and maintainability.

---

# Refactoring Skill

## Workflow Steps

1. **Identify Refactoring Goals**
   - Clarify what needs improvement (readability, performance, modularity).
   - Set measurable objectives.

2. **Plan Incremental Steps**
   - Break down refactoring into small, reversible changes.
   - Sequence steps to minimize risk.

3. **Apply Changes and Validate**
   - Make one change at a time.
   - Run tests and code review after each step.

4. **Document Refactoring**
   - Record rationale and outcomes for each change.

5. **Completion Check**
   - Ensure all goals are met and no regressions introduced.

## Decision Points
- If a change is risky, seek user approval before proceeding.
- If tests fail, revert and re-plan.

## Quality Criteria
- Refactoring is safe, incremental, and validated.
- Code quality and maintainability improve.
- No regressions or new bugs.

## Example Prompts
- "Refactor this function for readability."
- "Incrementally modularize this class."
- "Document the refactoring process."

## Related Customizations
Related Customizations
- testing skill for validation
- documentation skill for rationale and change logs
- clarification skill for clarifying refactoring goals
- planning skill for structuring refactoring steps
- code-review skill for reviewing refactored code
- skill-creation skill for evolving this skill or creating new refactoring workflows
