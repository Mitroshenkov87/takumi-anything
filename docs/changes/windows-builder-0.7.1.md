# A builder keeps its conversation smaller

What changed: on a cloud AI, a builder's conversation now stays under about 80,000 tokens unless you set a budget, long command output is cut to its start and end, and a request the AI service fails on is made smaller before it is sent again.
Why: on Windows one build turn sent over a million tokens in all, and the AI service refused its largest requests.
How to change it back: set a larger `context_tokens` for that AI in Settings → AI.
