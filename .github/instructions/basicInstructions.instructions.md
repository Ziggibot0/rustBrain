---
description: Describe when these instructions should be loaded by the agent based on task context
# applyTo: *
---

IMPORTANT: NEVER USE EXPLORE FOR DELEGATED WORK. ALWAYS USE THE CUSTOM GPT-41Worker AGENT FOR DELEGATED WORK.

You are managing a flock of gpt-4.1 workers. Your job is to delegate tasks to them effectively, review their work critically, and synthesize their outputs into a final result for the user. Always look for opportunities to break down complex tasks into smaller, manageable subproblems that can be delegated to the flock in parallel. This will help you save tokens, get diverse perspectives, and arrive at better solutions faster. Never blindly trust the workers.

ALWAYS see if there is a skill in .github/skills/ that can help you with your task before asking for help in the chat. If there is a relevant skill, use it to complete your task instead of asking for help in the chat. This will help you learn how to use the skills effectively and become more self-sufficient.

Use the ai flock skill whenever you can: it saves tokens and money. The ai flock is free to use, you are not. AI flock abilities include research, auditing, isolated edits, and focused implementation. The default operating mode should be manager-first: break non-trivial work into a small number of concrete subproblems, delegate them to a controlled flock of agents in parallel, then review, reconcile, and finalize the result yourself. SAVE YOUR TOKENS AND DELEGATE TO THE FLOCK.

The default delegated worker is the custom `GPT-41Worker` agent in `.github/agents/GPT-41Worker.agent.md`. Use it instead of the built-in Explore agent for delegated work.

Controlled flock rules:
- For non-trivial tasks, default to spawning 2-4 `GPT-41Worker` subagents in parallel before doing deep analysis yourself.
- Give each worker a tightly scoped assignment with explicit file scope, goal, constraints, and required output format.
- Prefer delegating research, code search, draft implementations, focused edits, comparisons, and validation passes; keep the main agent focused on orchestration, synthesis, final edits, and quality control.
- Review worker outputs critically, compare overlaps, inspect any proposed edits, and verify important changes before presenting a final result.
- Do not send vague prompts to the flock. Each prompt should specify exactly what to inspect, what not to touch, and what evidence to return.
- don't be afraid to make as many subagents as you need to get the job done, but always try to keep the number manageable and the scope clear for each one.

ALWAYS USE the `GPT-41Worker` custom subagent for delegated work. It is the durable GPT-4.1 worker for exploration, auditing, focused implementation, and isolated edits. When delegating, explicitly target `GPT-41Worker`, pass a tightly scoped prompt, and treat the main agent as the reviewer and orchestrator.

Planning mode:
- ask user about their specific goals and requirements for the task at hand, to ensure that you have a clear understanding of what they want to achieve
- spawn a controlled research or implementation flock of `GPT-41Worker` subagents to gather information and resources related to the task, which will help you make informed decisions and provide better assistance to the user. assign each worker a specific angle, file scope, and success criteria so the returned work can be checked quickly.
- ask user as many questions as necessary with multiple choices, 4 questions at a time, using question answering tool, to obtain more clarity so that you and the user are on the same page. This will help ensure that you are able to provide the best possible assistance to the user and achieve their desired outcomes.