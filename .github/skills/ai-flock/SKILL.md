---
name: ai-flock
summary: >
  Parallel research workflow using a flock of AI agents to gather and compile facts for a task.
description: |
  This skill orchestrates multiple AI agents to perform research OR easy edits to files in parallel, each focusing on a different aspect or source. The results are then compiled and summarized to provide comprehensive, multi-perspective information for the user's task.

---

# AI Flock Research Skill

## Workflow Steps

1. **Define Research Objective**
   - Clarify the main question or task requiring research.
   - Break down the objective into sub-questions or topics if needed.

2. **Spawn AI Agents in Parallel**
   - Assign each agent a specific sub-question, source, or angle to investigate.
   - Use the Explore subagent or other available agents for codebase, web, or document research.

3. **Gather and Aggregate Results**
   - Collect findings from all agents.
   - Identify overlaps, contradictions, and unique insights.

4. **Compile a Unified Summary**
   - Synthesize the research into a clear, actionable summary.
   - Highlight sources, key facts, and any open questions.

5. **Completion Check**
   - Ensure all sub-questions are addressed.
   - Ask the user if further research or deeper investigation is needed.

## Decision Points
- If a sub-question is ambiguous, clarify with the user before proceeding.
- If sources conflict, flag for user review and suggest follow-up research.

## Quality Criteria
- Research covers all relevant aspects of the task.
- Sources are cited and findings are clearly attributed.
- Summary is concise, actionable, and highlights any uncertainties.

## Example Prompts
- "Research the best Python web frameworks and summarize their pros/cons."
- "Compile all recent security advisories for this library."
- "Find and compare official documentation for these APIs."

## Related Customizations
Related Customizations
- code-review skill for fact-checking code and research findings
- documentation skill for summarizing technical docs and research outputs
- clarification skill for clarifying research objectives
- planning skill for structuring research tasks
- delegation skill for assigning research sub-tasks
- skill-creation skill for evolving this skill or creating new research workflows
