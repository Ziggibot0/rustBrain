---
name: performance-profiling
summary: >
  Workflow for profiling code, detecting bottlenecks, and suggesting optimizations.
description: |
  This skill automates performance analysis, identifies slow code paths, and recommends targeted improvements.

---

# Performance Profiling Skill

## Workflow Steps

1. **Define Performance Goals**
   - Clarify what needs to be optimized (speed, memory, I/O).
   - Set measurable targets.

2. **Profile Code**
   - Use profiling tools to measure performance.
   - Identify bottlenecks and hotspots.

3. **Analyze and Prioritize**
   - Rank issues by impact and ease of optimization.

4. **Optimize and Validate**
   - Apply targeted optimizations.
   - Re-profile and test after each change.

5. **Document Results**
   - Record before/after metrics and optimization rationale.

## Decision Points
- If profiling is inconclusive, try alternative tools or approaches.
- If optimizations conflict, prioritize based on goals.

## Quality Criteria
- Performance improvements are measurable and documented.
- No regressions or new issues.
- Optimizations align with user goals.

## Example Prompts
- "Profile this function for speed."
- "Find and fix memory bottlenecks."
- "Document performance improvements."

## Related Customizations
Related Customizations
- testing skill for validation and performance tests
- refactoring skill for code changes
- clarification skill for clarifying performance goals
- planning skill for structuring profiling and optimization steps
- documentation skill for recording performance results
- skill-creation skill for evolving this skill or creating new profiling workflows
