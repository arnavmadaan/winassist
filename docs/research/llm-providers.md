# Research: LLM providers (checked 2026-12-15)

## DeepSeek

Source: DeepSeek API docs (pricing and thinking-mode pages), plus third-party
summaries cross-checked against them.

* **Models** (as of Dec 2026): `deepseek-flash` (served by DeepSeek-V4.1-Flash)
  and `deepseek-v4-pro`. The legacy ids `deepseek-chat` / `deepseek-reasoner`
  were retired on 2026-07-24; `deepseek-v4-flash` still resolves but is served
  by V4.1 Flash.
* **API**: OpenAI-compatible at `https://api.deepseek.com` (also an
  Anthropic-format endpoint at `/anthropic`).
* **Context** 1M tokens, max output 384K. Both support tool calls and JSON
  output; Flash also supports vision (useful for the Sky-style screen feature).
* **Thinking**: on by default. Disable with `"thinking": {"type": "disabled"}`;
  effort via `reasoning_effort` (`low`/`high`/`max`). In thinking mode with
  `tools`, `reasoning_content` **must** be passed back on later requests or the
  API returns 400. Sampling params are ignored in thinking mode.
* **Price** (per 1M tokens, off-peak/peak): Flash input $0.15/$0.30
  (cache hit $0.003), output $0.60/$1.20; Pro input $0.66/$1.32, output
  $1.98/$3.96. Peak = 01:00–04:00 and 06:00–10:00 UTC on weekdays.

**Why Flash with thinking off is the default:** a desktop assistant's turns are
short tool-routing decisions where latency matters more than deep reasoning.
Users can switch to Low/High reasoning or to `deepseek-v4-pro` in Settings.

## OpenAI

OpenAI's model page features "GPT-6.3 Astra" (flagship) and "GPT-6 Luna"
(cost-efficient); exact API ids were inferred from URL slugs (`gpt-6.3-astra`,
`gpt-6-luna`) and **need verifying with a real key**. The page lists Responses
API support; WinAssist uses Chat Completions, which may need revisiting.

## Anthropic

Messages API, `anthropic-version: 2026-10-21`. Default `claude-opus-5-5`;
`claude-sonnet-5-5` and `claude-haiku-5-5` offered as faster/cheaper options.
Opus 5.5 thinking cannot be disabled (control with `output_config.effort`),
forced `tool_choice` is rejected (we use `auto`), thinking blocks must be
replayed unchanged, and `stop_reason: "refusal"` is handled explicitly.

## Sources

* DeepSeek pricing: https://api-docs.deepseek.com/quick_start/pricing
* DeepSeek thinking mode: https://api-docs.deepseek.com/guides/thinking_mode
* Morph DeepSeek pricing summary: https://www.morphllm.com/deepseek-api
* V4 model-name migration: https://wavespeed.ai/blog/posts/blog-deepseek-v4-model-name-migration/
* OpenAI models: https://developers.openai.com/api/docs/models.md
