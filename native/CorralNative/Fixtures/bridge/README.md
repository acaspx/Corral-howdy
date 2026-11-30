# Bridge fixtures (ADR-001)

The wire contract between the Rust core and CorralNative over the C ABI (docs/01 §2).
Both sides test against these files, so a change on one side fails the other side's tests.

Rust → Swift:
- `roster-v1.json` (`corral_native_set_roster`): at most 8 agents, most used first.
- `roster-cards-v1.json`: the same roster with run cards (SK-6): what each drop's hover card and
  result card show, from the core's projections. Agent text in them is already cleaned and capped;
  Swift bounds it again.
- `roster-logos-v1.json`: a drop's provider logo, as a path into Corral's `logos` folder
  (ADR-015). Swift checks the path and the file again.
- `roster-linked-v1.json`: linked apps (consumer Muse and your dot, ADR-005). A linked drop
  carries the app it opens in (`linked`), and `links` says which linked apps are shown, for the
  corral's right-click menu.
- `roster-checkpoint-v1.json`: a drop waiting on a checkpoint (M2). Its card carries the
  approval box, drawn only from the core's `checkpoint.opened` (title, the exact detail, class and
  risk), and the buttons Approve and Deny.
- `roster-edit-v1.json`: the same, with the call's arguments as `fields` for the edit sheet (the
  core's `RunCard.edit`): `text` and `number` can change, `fixed` is shown read-only.
- `notify-v1.json` (`corral_native_notify`): a checkpoint notification. Rust chooses the buttons
  (high and critical risks get no inline Approve); Swift only draws them.
- `authenticate-v1.json` (`corral_native_authenticate`): a Touch ID prompt. Rust asks; Swift reports.
- `voice-answer-v1.json`, `voice-answer-dictation-v1.json` (`corral_native_voice_answer`, ADR-018):
  Rust's answer to what push-to-talk heard. `dictation` puts the words in the prompt bar, unsent;
  `note` says what a spoken command did and `refused` why nothing happened, in the bar's line.

Swift → Rust, through the intent callback:
- `intent-*-v1.json`: what the user did (a tap, a notification button, a Touch ID result). SK-6
  adds a task deployed from a drop (`deployTask`), Stop, Send back and Retry.
  Linked apps add `showLinked`, `hideLinked` (from the right-click menu) and `openLinked` (the
  card's Open button). Rust checks the app and the look, saves the choice and opens the app.
  `stopAll` is the right-click menu's Stop all agents (Recall-all); Rust stops every working run.
  `approveCheckpoint` and `denyCheckpoint` answer the checkpoint on a card. They carry the
  checkpoint's ID, which is single use; Rust checks it's the one on that drop's card, and the
  policy checks the gesture (click or keyboard; Touch ID and voice never come this way).
  `editCheckpoint` is the edit sheet's Approve edited: only the fields that changed, key to the
  text typed. Rust merges them into the agent's arguments and checks them.
  `approveWithTouchId` is a critical checkpoint's Approve: the card asks, Rust has Swift's prompt
  ask macOS, and the result comes back as `authResult`, never from the card.
  `voiceHeard` is what push-to-talk heard, as one line of plain text. The core decides whether
  it's a command (stop, pause, a task, approve, deny) or dictation; a spoken approve reaches the
  policy as the voice gesture.

TP-BRIDGE-01..04, TP-SKEL-03..05, TP-LOGO-09, TP-LINK-03..05, TP-CHK-08, TP-CHK-15..18 and TP-HOVER-06, 08 (docs/04-test-plan.md).
