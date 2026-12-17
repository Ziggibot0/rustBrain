---
name: security-audit
summary: >
  Workflow for checking code for vulnerabilities, unsafe patterns, and compliance with security best practices.
description: |
  This skill automates security checks, flags risky code, and ensures compliance with standards like OWASP or language-specific guidelines.

---

# Security Audit Skill

## Workflow Steps

1. **Identify Security Scope**
   - Determine which parts of the code or system need auditing.
   - Clarify relevant standards (e.g., OWASP, language-specific).

2. **Automated Security Checks**
   - Run static analysis, linters, or vulnerability scanners.
   - Flag known unsafe patterns or dependencies.

3. **Manual Review**
   - Inspect code for logic flaws, injection risks, or insecure defaults.
   - Cross-check with published security guidelines.

4. **Report and Remediate**
   - Summarize findings with references to standards.
   - Propose and implement fixes.

5. **Verify and Monitor**
   - Re-test after fixes.
   - Set up ongoing monitoring if needed.

## Decision Points
- If a vulnerability is unclear, escalate for expert review.
- If automated tools are unavailable, proceed with manual checks.

## Quality Criteria
- All critical vulnerabilities are identified and addressed.
- Findings are referenced to standards.
- Fixes are verified and documented.

## Example Prompts
- "Audit this code for security issues."
- "Check for OWASP compliance."
- "Scan dependencies for vulnerabilities."

## Related Customizations
Related Customizations
- code-review skill for general review and security checklists
- dependency-management skill for package checks
- clarification skill for clarifying security requirements
- planning skill for structuring audit steps
- documentation skill for recording findings
- skill-creation skill for evolving this skill or creating new audit workflows
