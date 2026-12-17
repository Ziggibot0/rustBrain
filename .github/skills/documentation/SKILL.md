---
name: documentation
summary: >
  Workflow for ensuring code, APIs, and workflows are well-documented and automating doc generation or checks.
description: |
  This skill enforces documentation standards, automates doc generation, and checks for completeness and clarity.

---

# Documentation Skill

## Workflow Steps

1. **Identify Documentation Needs**
   - Determine what needs documentation (code, APIs, workflows).
   - Clarify required formats and standards.

2. **Generate or Update Docs**
   - Create or update docstrings, markdown files, or API docs.
   - Use automation tools where possible.

3. **Check Completeness and Clarity**
   - Review docs for accuracy, completeness, and readability.
   - Flag missing or outdated sections.

4. **Link to Code and Tests**
   - Ensure docs reference relevant code, tests, and examples.

5. **Enforce Standards**
   - Validate against style guides and templates.

## Decision Points
- If documentation is ambiguous, clarify with the user.
- If automation is not possible, proceed with manual review.

## Quality Criteria
- All critical components are documented.
- Docs are clear, accurate, and up-to-date.
- Standards are consistently applied.

## Example Prompts
- "Document this function and its parameters."
- "Generate API docs for this module."
- "Check if the documentation is complete."

## Related Customizations
Related Customizations
- testing skill for code examples and doc validation
- code-review skill for doc checks
- clarification skill for clarifying documentation needs
- planning skill for structuring documentation projects
- skill-creation skill for evolving this skill or creating new documentation workflows
