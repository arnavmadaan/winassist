# Feature: LLM providers (BYOK)

| Provider | Wire format | Default model | Notes |
|---|---|---|---|
| **DeepSeek** (default) | OpenAI Chat Completions at `https://api.deepseek.com` | `deepseek-flash` | Also `deepseek-v4-pro`. Thinking is on by default at DeepSeek; WinAssist sends `thinking: {type: disabled}` unless Reasoning is Low/High. |
| OpenAI | Chat Completions at `https://api.openai.com/v1` | `gpt-6-luna` | Model id inferred from OpenAI's docs; **verify** and change in Settings if needed. |
| Anthropic Claude | Messages API, `anthropic-version: 2026-10-21` | `claude-opus-5-5` | Thinking can't be disabled on Opus 5.5, so "Off" maps to `effort: low`. Server-side refusal fallback enabled (`fallbacks: "default"`). |
| Custom | OpenAI-compatible | `llama3.1` | Ollama, LM Studio, OpenRouter, vLLM… Key optional. |

## Reasoning setting

| Setting | DeepSeek | OpenAI | Claude |
|---|---|---|---|
| Off (fastest) | `thinking: disabled` | (omitted) | `effort: low` |
| Low | `thinking: enabled`, `reasoning_effort: low` | `reasoning_effort: low` | `effort: low` |
| High | `thinking: enabled`, `reasoning_effort: high` | `reasoning_effort: high` | `effort: high` |

## Replay rules handled for you

* DeepSeek: with thinking on and tools present, `reasoning_content` from every
  assistant turn is sent back (otherwise HTTP 400).
* Claude: the full assistant content (including `thinking` blocks) is sent back
  verbatim; consecutive tool results are grouped into one user message.

## Code

`crates/assistant-core/src/llm/` — `openai_compat.rs`, `anthropic.rs`,
`mock.rs`. Request bodies and response parsing are pure functions with unit
tests for each rule above.

## Adding a provider

Implement `LlmProvider::chat(messages, tools)`, add a `ProviderKind` variant
with defaults, and route it in `build_provider`.
