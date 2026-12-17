---
name: delegation
summary: >
  Delegation workflow for assigning sub-tasks to agents or subagents and coordinating their execution.
description: |
  This skill enables the agent to distribute work across multiple agents or subagents, track delegated tasks, and aggregate results for efficient parallel or sequential execution.

---

# Delegation Skill
Remember to use the GPT-41Worker agent for all delegated work instead of the Explore agent, as the GPT-41Worker is specifically designed for focused, scoped tasks and will provide more reliable results for delegation.

## Workflow Steps

1. **Identify Tasks to Delegate**
   - Review the plan or current workload for tasks suitable for delegation.
   - Clarify requirements and expected outcomes for each task.

2. **Assign to Agents or Subagents**
   - Select the best agent(s) for each sub-task (e.g., research, implementation, testing).
   - Provide clear instructions and context for each assignment.

3. **Monitor Progress**
   - Track the status of each delegated task (not-started, in-progress, completed).
   - Check in with agents as needed and resolve blockers.

4. **Aggregate Results**
   - Collect outputs from all agents.
   - Synthesize findings, implementations, or test results into a unified deliverable.

5. **Completion Check**
   - Ensure all delegated tasks are finished and meet requirements.
   - Review with the user for completeness and quality.

## Decision Points
- If an agent is overloaded or blocked, reassign or split the task.
- If results are inconsistent, flag for review and reconciliation.

## Quality Criteria
- Delegated tasks are well-defined and matched to agent strengths.
- Progress is tracked and visible.
- Results are integrated and meet the original goal.

## Example Prompts
- "Delegate research and implementation to different agents."
- "Assign these tasks for parallel execution."
- "Aggregate results from all subagents."

## Related Customizations
Related Customizations
- planning skill for task breakdown and sequencing
- ai-flock-research skill for parallel research
- clarification skill for clarifying delegated tasks
- documentation skill for tracking delegated work
- skill-creation skill for evolving this skill or creating new delegation workflows
