---
name: release-deployment
summary: >
  Workflow for automating and checking release, deployment, and rollback processes.
description: |
  This skill ensures safe, repeatable, and well-documented releases, including deployment validation and rollback strategies.

---

# Release/Deployment Skill

## Workflow Steps

1. **Plan the Release**
   - Define release goals, scope, and schedule.
   - Clarify versioning and rollback requirements.

2. **Prepare Artifacts**
   - Build and package code for release.
   - Run pre-release tests and checks.

3. **Deploy and Validate**
   - Deploy to the target environment.
   - Validate deployment with smoke tests and monitoring.

4. **Monitor and Rollback if Needed**
   - Watch for issues post-deployment.
   - Roll back if critical problems are detected.

5. **Document and Announce**
   - Record release notes, changes, and known issues.
   - Announce release to stakeholders.

## Decision Points
- If deployment fails, trigger rollback and diagnose.
- If validation is incomplete, halt release and investigate.

## Quality Criteria
- Releases are safe, validated, and well-documented.
- Rollbacks are reliable and tested.
- Stakeholders are informed.

## Example Prompts
- "Automate the release process for this app."
- "Deploy and validate this build."
- "Prepare rollback steps for this release."

## Related Customizations
Related Customizations
- testing skill for pre/post-release checks and deployment validation
- documentation skill for release notes and deployment guides
- clarification skill for clarifying release requirements
- planning skill for structuring release cycles
- code-review skill for reviewing release scripts
- skill-creation skill for evolving this skill or creating new release workflows
