# Spend limits

Corral meters what every request costs before it's sent, and won't send one that could take an agent past a hard cap.

| Limit | Default |
|---|---|
| One run | $1 |
| One agent, per month | $25 |
| All agents together, per month | $100 |

- Each agent's cap is in its settings, in the main window.
- **The soft limit.** A run that reaches its soft limit stops and asks before spending more. It never goes on unanswered.
- **Loops.** If an agent makes the same call with the same arguments over and over, from the fifth time each one waits for you, even if it would otherwise be allowed.
- **Agents running at once** share the caps. Their spend is counted together, so several runs can't overshoot a cap between them.
- **Agents on a subscription** cost nothing per task here, and your plan's own limits apply. For GPT on a ChatGPT plan, Corral shows when you've hit the plan's limit, with a link to manage it.

The provider's own dashboard is the final word on what you've been billed. Setting a limit there too is a good idea.
