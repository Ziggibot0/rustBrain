---
name: skill-creation
summary: >
  Workflow for creating high-quality, reusable skills, including referencing and integrating other skills.
description: |
  This skill guides the agent to extract workflows, clarify requirements, and draft new SKILL.md files that are modular, reference related skills, and follow best practices for skill design.

---

# Skill Creation Skill

## Workflow Steps

1. **Extract Workflow or Methodology**
   - Review the conversation or user request for step-by-step processes, decision points, and quality criteria.
   - Generalize any repeated or effective patterns into a reusable workflow.

2. **Clarify Requirements**
   - Ask the user about the intended outcome, scope (workspace or personal), and desired workflow depth (checklist or multi-step).
   - Resolve ambiguities before drafting.

3. **Draft the SKILL.md**
   - Use clear, actionable steps and decision points.
   - Reference related or prerequisite skills in a "Related Customizations" section to encourage modularity and reuse.
   - Include example prompts and quality criteria.

4. **Iterate and Refine**
   - Identify weak or ambiguous parts and ask the user for clarification.
   - Update the skill based on feedback and best practices.

5. **Finalize and Summarize**
   - Summarize what the skill produces and how it integrates with other skills.
   - Suggest example prompts and related customizations.

## Decision Points
- If the workflow is unclear, clarify with the user before proceeding.
- If the skill could benefit from other skills, reference them explicitly.

## Quality Criteria
- Skills are modular, reusable, and reference related skills.
- Steps are clear, actionable, and adaptable.
- The skill is easy to maintain and extend.

## Example Prompts
- "Create a skill for code review."
- "Draft a SKILL.md for automated testing."
- "How should I structure a research skill?"

## Related Customizations
- clarification skill for resolving vague requests
- planning skill for structuring workflows
- code-review skill for reviewing new skills
- documentation skill for writing clear SKILL.md files
- Always reference other relevant skills in new skills for better integration
