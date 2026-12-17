---
name: clarification
summary: >
  Clarification workflow for resolving vague, ambiguous, or incomplete user requests before proceeding with implementation.
description: |
  This skill guides the agent to identify unclear requirements, ask targeted questions, and confirm understanding with the user, ensuring that all necessary details are gathered before taking action. It prevents incorrect assumptions and enables precise, user-aligned results.

---

# Clarification Skill

## Workflow Steps

1. **Detect Ambiguity or Gaps**
   - Analyze the user’s request for vague, missing, or conflicting information.
   - List all points that are unclear or could be interpreted in multiple ways.

2. **Formulate Clarifying Questions**
   - Draft concise, targeted questions to resolve each ambiguity or gap.
   - Prioritize questions that unblock the workflow or affect major decisions.

3. **Engage the User**
   - Present questions in a clear, organized manner.
   - Allow for both fixed-choice and freeform answers as appropriate.

4. **Confirm Understanding**
   - Summarize the clarified requirements back to the user for confirmation.
   - Adjust the plan or implementation based on user feedback.

5. **Proceed with Confidence**
   - Only begin substantive work once all critical ambiguities are resolved.
   - If new ambiguities arise, repeat the clarification process.

## Decision Points
- If the user cannot clarify, suggest reasonable defaults and confirm acceptance.
- If requirements change mid-process, revisit earlier clarifications.

## Quality Criteria
- All critical requirements are explicitly confirmed before work begins.
- No major assumptions are made without user approval.
- The user feels guided, not interrogated.

## Example Prompts
- "What do you mean by 'optimize'? Speed, memory, or something else?"
- "Which file should this feature be added to?"
- "Can you clarify the expected output format?"

## Related Customizations
Related Customizations
- planning skill for structuring clarified requirements
- delegation skill for assigning clarified tasks
- documentation skill for recording clarifications
- code-review skill for reviewing clarified requirements
- skill-creation skill for evolving this skill or creating new clarification workflows
