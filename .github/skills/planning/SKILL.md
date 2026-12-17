---
name: planning
summary: >
  Structured planning workflow for breaking down complex tasks into actionable steps and tracking progress.
description: |
  This skill guides the agent to decompose high-level goals into sequenced, prioritized sub-tasks, enabling effective project management and execution for coding, research, or multi-step workflows.

---

# Planning Skill

## Workflow Steps

1. **Define the Goal**
   - Clarify the main objective or deliverable.
   - Ask the user for any constraints, deadlines, or priorities.

2. **Break Down into Sub-Tasks**
   - Decompose the goal into smaller, actionable steps.
   - Identify dependencies and logical order.

3. **Prioritize and Sequence**
   - Order tasks by importance, urgency, or dependency.
   - Flag any tasks that can be parallelized.

4. **Track Progress**
   - Mark tasks as not-started, in-progress, or completed.
   - Update the plan as work progresses or requirements change.

5. **Completion Check**
   - Ensure all sub-tasks are finished and the main goal is met.
   - Review with the user for any missed requirements.

## Decision Points
- If a task is ambiguous, clarify with the user before proceeding.
- If priorities shift, re-sequence tasks accordingly.

## Quality Criteria
- All steps are actionable and clearly defined.
- Dependencies and priorities are explicit.
- Progress is visible and up-to-date.

## Example Prompts
- "Plan the steps to refactor this module."
- "Break down this project into actionable tasks."
- "What should I do first to implement this feature?"

## Related Customizations
Related Customizations
- delegation skill for assigning tasks and tracking progress
- ai-flock-research skill for research sub-tasks
- clarification skill for clarifying goals and requirements
- documentation skill for recording plans
- code-review skill for reviewing plans
- skill-creation skill for evolving this skill or creating new planning workflows
