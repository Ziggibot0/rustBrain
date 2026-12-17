---
name: dependency-management
summary: >
  Workflow for managing, updating, and checking dependencies for vulnerabilities and hygiene.
description: |
  This skill automates dependency updates, checks for known vulnerabilities, and enforces best practices for package management.

---

# Dependency Management Skill

## Workflow Steps

1. **Inventory Dependencies**
   - List all direct and transitive dependencies.
   - Identify outdated or unused packages.

2. **Check for Vulnerabilities**
   - Scan dependencies using security databases or tools.
   - Flag known issues and suggest upgrades.

3. **Update and Test**
   - Apply safe updates to packages.
   - Run tests to ensure compatibility.

4. **Enforce Hygiene**
   - Remove unused or deprecated dependencies.
   - Document changes and rationale.

5. **Monitor Ongoing**
   - Set up alerts or schedules for regular checks.

## Decision Points
- If an update breaks compatibility, suggest alternatives or workarounds.
- If a vulnerability cannot be fixed, escalate for review.

## Quality Criteria
- All dependencies are up-to-date and secure.
- Changes are tested and documented.
- No unnecessary packages remain.

## Example Prompts
- "Update all dependencies safely."
- "Check for vulnerable packages."
- "Remove unused dependencies."

## Related Customizations
Related Customizations
- security-audit skill for vulnerability checks
- testing skill for compatibility and integration tests
- clarification skill for clarifying dependency requirements
- planning skill for structuring update and audit cycles
- documentation skill for recording dependency changes
- skill-creation skill for evolving this skill or creating new dependency workflows
