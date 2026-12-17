---
name: code-review
summary: >
  Multi-step code review workflow that checks code against real, published documentation and standards.
description: |
  This skill guides the agent through a thorough code review process, requiring checks against authoritative documentation (e.g., PEP8, OWASP, official API docs). It enforces a repeatable, high-quality review workflow for any codebase.

---

# Code Review Skill

## Workflow Steps

1. **Identify Review Scope**
   - Determine the language, framework, and type of code (e.g., Python, API, security, style).
   - Ask the user for any specific standards or documentation to prioritize.

2. **Fetch Relevant Documentation**
   - Locate and reference authoritative documentation for the code being reviewed (e.g., PEP8 for Python style, OWASP for security, official API docs for libraries).
   - Summarize the key criteria from the documentation relevant to the code under review.

3. **Automated Checks**
   - Run linters, static analysis, or other automated tools where possible.
   - Compare code patterns to documentation requirements.

4. **Manual Review**
   - Step through the code, checking for:
     - Adherence to style and formatting guides
     - Correctness and logic errors
     - Security best practices
     - API usage and documentation compliance
   - For each issue found, cite the relevant documentation section or link.

5. **Summarize Findings**
   - List all issues, each with a reference to the documentation or standard violated.
   - Suggest actionable fixes or improvements.

6. **Completion Check**
   - Confirm all steps have been followed and all findings are documented.
   - Ask the user if further review or a different standard is needed.

## Decision Points
- If documentation is ambiguous or not found, ask the user for clarification or alternative sources.
- If automated tools are not available, proceed with manual review and document limitations.

## Quality Criteria
- Every issue must be linked to a real, published documentation source.
- The review must be comprehensive, covering style, correctness, security, and documentation.
- The workflow must be repeatable and adaptable to different languages and standards.

## Example Prompts
- "Review this Python file for PEP8 and security issues."
- "Check this API implementation against the official docs."
- "Is this code compliant with OWASP recommendations?"

## Related Customizations
Related Customizations
- testing skill for automated checks and test coverage
- security-audit skill for security review
- documentation skill for documentation enforcement
- clarification skill for clarifying review scope
- planning skill for structuring review steps
- skill-creation skill for evolving this skill or creating new review workflows
