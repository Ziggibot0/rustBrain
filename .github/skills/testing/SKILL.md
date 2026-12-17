---
name: testing
summary: >
  Workflow for writing, running, and interpreting unit, integration, and system tests to validate code changes.
description: |
  This skill enforces best practices for test-driven development, continuous validation, and actionable feedback on code quality.

---

# Testing Skill

## Workflow Steps

1. **Identify What to Test**
   - Determine the scope (unit, integration, system).
   - Clarify expected behaviors and edge cases.

2. **Write or Update Tests**
   - Create new tests or update existing ones for new/changed code.
   - Ensure tests are clear, isolated, and repeatable.

3. **Run Tests**
   - Execute tests in the appropriate environment.
   - Capture results and failures.

4. **Interpret Results**
   - Analyze failures and unexpected outcomes.
   - Suggest fixes or improvements.

5. **Enforce Test Coverage**
   - Check for untested code paths.
   - Recommend additional tests if needed.

## Decision Points
- If tests are flaky or unreliable, flag for review.
- If coverage is insufficient, prompt for more tests.

## Quality Criteria
- All critical paths are tested.
- Tests are reliable and meaningful.
- Failures are actionable and clearly explained.

## Example Prompts
- "Write unit tests for this function."
- "Run all tests and summarize failures."
- "What is the test coverage for this module?"

## Related Customizations
Related Customizations
- error-diagnosis skill for debugging failures
- documentation skill for test docs and coverage reports
- clarification skill for clarifying test requirements
- planning skill for structuring test plans
- code-review skill for reviewing test quality
- skill-creation skill for evolving this skill or creating new testing workflows
