---
name: data-validation
summary: >
  Workflow for ensuring data integrity, schema compliance, and input/output validation.
description: |
  This skill automates data checks, validates against schemas, and enforces input/output constraints for robust applications.

---

# Data Validation Skill

## Workflow Steps

1. **Define Data Requirements**
   - Clarify expected formats, types, and constraints.
   - Reference schemas or standards as needed.

2. **Automate Validation**
   - Use tools or scripts to check data integrity and compliance.
   - Flag invalid or suspicious data.

3. **Manual Review**
   - Inspect edge cases or ambiguous data manually.

4. **Report and Remediate**
   - Summarize validation results and suggest fixes.
   - Implement corrections as needed.

5. **Monitor Ongoing**
   - Set up regular validation checks if appropriate.

## Decision Points
- If data is ambiguous, clarify requirements with the user.
- If validation tools are unavailable, proceed with manual checks.

## Quality Criteria
- All data meets defined requirements.
- Issues are clearly reported and fixed.
- Validation is ongoing and automated where possible.

## Example Prompts
- "Validate this dataset against the schema."
- "Check input data for errors."
- "Summarize data validation issues."

## Related Customizations
Related Customizations
- testing skill for data tests and validation scripts
- documentation skill for data formats and validation rules
- clarification skill for clarifying data requirements
- planning skill for structuring validation steps
- code-review skill for reviewing validation logic
- skill-creation skill for evolving this skill or creating new data validation workflows
