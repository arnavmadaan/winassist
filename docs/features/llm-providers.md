# Feature: LLM providers (BYOK)

| Provider | Wire format | Default model | Notes |
|---|---|---|---|
| **DeepSeek** (default) | OpenAI Chat Completions at `https://api.deepseek.com` | `deepseek-flash` | Also `deepseek-v4-pro`. Thinking is on by default at DeepSeek; WinAssist sends `thinking: {type: disabled}` unless Reasoning is Low/High. |
| OpenAI | Responses API at `https://api.openai.com/v1` | `gpt-6-luna` | Chat Completions only allows tools with reasoning `none`, which not every model accepts. Sent with `store: false`. |
| Anthropic Claude | Messages API, `anthropic-version: 2026-10-21` | `claude-opus-5-5` | Thinking can't be disabled on Opus 5.5, so "Off" maps to `effort: low`. Server-side refusal fallback enabled (`fallbacks: "default"`). |
| Custom | OpenAI-compatible | `llama3.1` | Ollama, LM Studio, OpenRouter, vLLM… Key optional. |

## Reasoning setting

| Setting | DeepSeek | OpenAI | Claude |
|---|---|---|---|
| Off (fastest) | `thinking: disabled` | `effort: none` (`low` on models without `none`) | `effort: low` |
| Low | `thinking: enabled`, `reasoning_effort: low` | `effort: low` | `effort: low` |
| High | `thinking: enabled`, `reasoning_effort: high` | `effort: high` | `effort: high` |

## Replay rules handled for you

* DeepSeek: with thinking on and tools present, `reasoning_content` from every
  assistant turn is sent back (otherwise HTTP 400).
* Claude: the full assistant content (including `thinking` blocks) is sent back
  verbatim; consecutive tool results are grouped into one user message.
  WinAssist removes old screenshots from the history, which would invalidate
  thinking blocks, so it asks Claude to drop such blocks instead of refusing
  the request (`prefix_mismatch_behavior: drop_block`).
* OpenAI: every output item, including encrypted reasoning, is sent back.

## When something goes wrong

* Connection errors, 408, 429 and 5xx are retried twice (0.8 s, 3 s, or the
  provider's `Retry-After` up to 20 s). An empty balance is not retried.
* Errors say what to do first ("The API key was not accepted. Check it in
  Settings."), then quote the provider.
* A reply that stops early is never treated as finished: tool calls from it
  don't run. Replies cut off by the length limit say so.
* There is no limit on total reply time, only 180 s without any data.

## Code

`crates/assistant-core/src/llm/` — `openai_compat.rs` (DeepSeek, custom),
`openai_responses.rs`, `anthropic.rs`, `sse.rs`, `mock.rs`. Request bodies and response parsing are pure functions with unit
tests for each rule above; `tests/wire.rs` runs each provider over real HTTP
against a local server. None of it has been run with a real key yet.

## Adding a provider

Implement `LlmProvider::chat(messages, tools)`, add a `ProviderKind` variant
with defaults, and route it in `build_provider`.
