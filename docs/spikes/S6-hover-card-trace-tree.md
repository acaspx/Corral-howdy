# Spike S6: hover card, trace tree and agent logos in SwiftUI

Issue #12. Written 2026-12-18, after the surfaces shipped. The spike's questions were answered by building them, so this records what was decided and where to find it. One question needs a Mac and moves to #7.

## Answers

1. **Does hover tracking work in the non-activating `CorralPanel` without taking focus?**
   - **Yes.** The corral reports which drop the pointer is over, and the hover card opens in its own non-activating `CorralCardPanel`. Neither panel becomes key, so the app you're in keeps focus.
   - Timing follows docs/07 §7: the card opens after the 120 ms intent delay and stays while the pointer is on the drop or the card. It closes 260 ms after the pointer leaves both, and its buttons ignore input for its first 300 ms.
   - Tests: TP-HOVER-01, TP-HOVER-02 and TP-HOVER-05 in `CorralHoverTests.swift` and `CorralCardsTests.swift`.
2. **Does the trace tree go in the corral panel or a panel of its own?**
   - **A panel of its own** (`CorralTracePanel`, `Trace/CorralTraceController.swift`), borderless, at the corral's level.
   - It rises from the corral's top, or from above the prompt bar when the bar is open. It shows only while a run is going or a finished column is still folding. It never takes focus, and clicks between its cards reach whatever is underneath.
   - Height budget: at most 3 columns. Further runs collapse into "+N more running", with needs-you columns first (TP-TRACE-02). Each column's wire ends at its agent's drop (TP-TRACE-03). Tests: `CorralTraceTreeTests.swift`, `CorralTraceWireTests.swift`.
3. **Do the paper and veil materials stay readable over light, dark and busy wallpapers?**
   - **Not yet answered.** It needs eyes on real hardware, so it's part of the on-Mac check in #7.
   - Reduce Transparency and Increase Contrast fall back as docs/07 §7 describes.
4. **Logo import: which library?**
   - **No library.** Logos are decoded with ImageIO and drawn at 46% of the drop, above the glass. With no logo, the drop shows the provider's glyph, then a monogram (TP-LOGO-03, `CorralLogoTests.swift`).
   - Provider logos are fetched once when a key is connected, checked, and kept in Corral's own folder. A logo the user assigns takes precedence ([ADR-015](../adr/015-provider-logos.md)).
   - Provider logos are PNG or ICO only (`logos.rs`, `CorralLogo.swift`).
   - A custom agent's manifest may name a `.png`, `.jpg`, `.svg` or `.webp` icon, which is copied into its folder (`agent_manifests.rs`). This write-up didn't check how an SVG one is drawn.

## What changed from the plan

- The prototype became the shipped code. The cards are wired to the core, as M4 needed, rather than running from fixture snapshots alone.
- The design tokens are in docs/07 §9.
