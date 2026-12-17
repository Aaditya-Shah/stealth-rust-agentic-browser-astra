# Aster UI <-> Rust protocol, v0.2 additions

This extends `docs/PROTOCOL.md`. All the v1 rules still hold (transport, camelCase, CSP: no
inline scripts). These are the new messages for modes, AI providers, voice, the agent bridge, and
the developer / cybersecurity tools. New `Settings` fields (see `aster_storage::Settings`) arrive
in the existing `settings` message, so the settings page binds them with the existing
`setSetting {key, value}`:

- `mode`: "lite" | "standard" | "stealth" | "custom"
- `extensionsEnabled`, `devToolsEnabled`, `proxyEnabled`, `agentBridgeEnabled`: bool
- `downloadConcurrency`: 1..16
- `voiceEnabled`: bool
- `activeProvider`: provider id
- `agentBridgePort`: 0..65535

## Modes

The UI shows a prominent mode switcher (segmented control) — Lite · Standard · Stealth · Custom —
in the sidebar footer or a menu, plus the same control on the settings General page.

- Switching mode = `setSetting {key:"mode", value:"stealth"}`. The core applies that mode's
  defaults and replies with a fresh `settings` (which the UI reflects). Animate the change.
- Lite = exactly the v1 feature set: no extensions, no dev tools, no proxy, no bridge. The UI
  hides the extensions, dev-tools and agent panels while `mode === "lite"`.
- Turning ON a feature the current preset mode disables (e.g. toggling extensions in Lite, or
  opening the Extensions page and enabling one) = send the feature's `setSetting` as normal; the
  core will move `mode` to "custom" and send `settings` back. The UI should not itself set
  "custom"; just reflect what comes back. For the specific case "in Lite, user clicks
  Plugins/Extensions and enables one", send `setSetting {key:"extensionsEnabled", value:true}`.
- Stealth = Standard + dev tools on. Show a one-line banner the first time dev tools appear:
  "Developer tools let you inspect and test. Only test systems you own or are authorized to test."

## AI providers

- `request {reqId, kind:"providers"}` -> `response.data = { active: "<id>", items: ProviderView[] }`
  (ProviderView = `aster_providers::ProviderView`: id, name, apiStyle, baseUrl, models, envKey,
  keyless, enabled, configured, keyHint, endpoint, model, custom). There are 200+ items; the UI
  shows a searchable list, a per-provider row with enable toggle, API key field (shows keyHint,
  never the full key), endpoint override, and model picker.
- `setProviderConfig {id, enabled?, apiKey?, endpoint?, model?}` — only the fields present are
  changed (so omitting apiKey keeps the stored one). Core replies `toast`.
- `addProvider {def:{id,name,apiStyle,baseUrl,models,envKey,keyless}, config:{enabled,apiKey,endpoint,model}}`
  for a user-defined custom provider. `apiStyle` in "openai"|"anthropic"|"google"|"ollama".
- `removeProvider {id}` (custom only).
- `setSetting {key:"activeProvider", value:id}` chooses the default provider for AI/voice/agent.
- `testProvider {id}` -> `toast` (success/error) after a tiny live chat call.

## Voice / agent chain

Hold a hotkey (Alt) to talk; on release the spoken (or typed) task runs through an agent chain
that uses the active provider and can drive the browser.

- The UI owns the hold-to-talk overlay. On `keydown` Alt (when `voiceEnabled` and not typing in a
  field) it opens a listening overlay; on `keyup` Alt it closes it and submits. It tries
  `webkitSpeechRecognition` / `SpeechRecognition` if the engine provides it; the overlay always
  also has a text input so the user can type the task (speech support varies by engine).
- Submit a task with `agentTask {prompt}`.
- The core runs the chain and streams progress back as `agent` messages:
  `{type:"agent", phase, text, step?}` where phase in
  "started" | "thinking" | "action" | "observation" | "result" | "error".
  The UI shows these in the overlay / an "assistant" panel. `result` closes the run.
- `agentCancel` stops the current run.

## Agent bridge (MCP + CLI)

- `request {reqId, kind:"bridgeInfo"}` -> `response.data = { running, port, mcpUrl, rpcUrl, token,
  tools:[{name, description}] }`. The UI shows: enable toggle (`setSetting agentBridgeEnabled`),
  the port, the MCP URL to paste into an external agent's config, a "Copy MCP config" button
  (copies a ready JSON snippet), and the tool list. When `agentBridgeEnabled` flips, the core
  starts/stops the server and sends a fresh `bridgeInfo`-shaped `settings`/`toast`.

## Developer / cybersecurity tools (dev tools / Stealth only)

Internal page `aster://devtools` (UI-rendered) with three tabs. The UI only shows these when
`devToolsEnabled`.

Request / response inspector + proxy:
- `setSetting {key:"proxyEnabled", value:true}` starts/stops the loopback capture proxy. Core
  replies `settings` + `toast` with the port.
- `request {reqId, kind:"flows"}` -> `response.data = Flow[]` (`aster_devtools::Flow`). Poll while
  the inspector tab is open (e.g. every 1.5s).
- `clearFlows`. `replayFlow {id}` -> `toast` + the inspector refreshes.

Live page edit (local view only, like DevTools "edit as HTML"):
- `liveEdit {on}` — core injects/removes the edit script in the ACTIVE content tab. The page
  becomes editable in this view only; it never changes the server or other visitors. Show a
  persistent "Editing this page locally" chip while on.

Security scanner (authorized targets only):
- The UI has a target field and a required checkbox "I am authorized to test this target".
- `scanTarget {target, authorized, paths?}` -> `response`? No — use request form:
  `request {reqId, kind:"scan", target, authorized, paths}` -> `response.data = Finding[]`
  (`aster_devtools::Finding`). If `authorized` is false or the target is malformed the core
  replies `response.ok=false` with an error the UI shows inline. The scanner is non-destructive.

## What the UI must NOT offer

There is no feature to serve the user's own page under another site's domain, or to make a page
look hosted by a domain the user doesn't control. If such a thing is described anywhere, it is out
of scope. Local-view page editing is the supported, honest capability.
