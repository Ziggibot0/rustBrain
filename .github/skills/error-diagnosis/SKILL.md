---
name: error-diagnosis
summary: >
  Workflow for diagnosing, categorizing, and recovering from errors or failures in code, builds, or workflows.
description: |
  This skill guides the agent to systematically identify errors, determine their root causes, suggest fixes, and verify recovery, ensuring robust and resilient development.

---

# Error Diagnosis Skill

## Workflow Steps

1. **Detect and Capture Error**
   - Identify error messages, stack traces, or failure symptoms.
   - Record the context and conditions under which the error occurred.

2. **Categorize Error**
   - Classify the error (syntax, logic, dependency, environment, etc.).
   - Prioritize based on severity and impact.

3. **Investigate Root Cause**
   - Analyze logs, code, and recent changes.
   - Research similar issues in documentation or online sources.

4. **Propose and Apply Fixes**
   - Suggest one or more solutions.
   - Implement the fix and document the change.

5. **Verify Recovery**
   - Re-run tests or workflows to confirm resolution.
   - Monitor for recurrence or side effects.

## Decision Points
- If the root cause is unclear, escalate for deeper investigation or user input.
- If multiple fixes are possible, recommend the safest or most effective.

## Quality Criteria
- Errors are fully diagnosed and resolved, not just patched.
- Fixes are documented and verified.
- No new issues are introduced.

## Example Prompts
- "Diagnose and fix this build error."
- "Why is this test failing?"
- "How do I recover from this crash?"

## Related Customizations
Related Customizations
- testing skill for verification and debugging failures
- documentation skill for recording fixes and writing clear explanations
- clarification skill for resolving ambiguous errors or requirements
- planning skill for structuring error investigation workflows
- code-review skill for reviewing fixes
- skill-creation skill for evolving this skill or creating new diagnostic workflows
