// CorralTalkKeyTests.swift: the hold-to-talk shortcut and the microphone permission (M6 item 4;
// TP-VOICE-01, 03, 05; ADR-018). Holding the shortcut works with the bar closed: the bar opens
// listening, so the microphone indicator is always on screen while audio is captured, and letting
// go hands the words to Rust like the mic button. macOS asks for the microphone the first time
// push-to-talk is used, never before; denied, nothing is captured and the bar's line says how to
// allow it, with a button that opens the Microphone pane of System Settings.
import Testing
import Foundation
import Carbon.HIToolbox
@testable import CorralNative

private func scratchDefaults() -> UserDefaults {
    let name = "corral.tests.talk.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defaults.removePersistentDomain(forName: name)
    return defaults
}

@Test("TP-VOICE-01 ⌃⌥V by default; a choice is remembered; an unknown saved value falls back")
func talkKeyIsRemembered() {
    let defaults = scratchDefaults()
    #expect(CorralTalkKey.load(from: defaults) == .controlOptionV)
    CorralTalkKey.off.save(to: defaults)
    #expect(CorralTalkKey.load(from: defaults) == .off)
    defaults.set("hyper-v", forKey: CorralTalkKey.defaultsKey)
    #expect(CorralTalkKey.load(from: defaults) == .controlOptionV)
}

@Test("TP-VOICE-01 each choice names its keys, Off registers nothing, and none is a summon key")
func talkKeyChoices() {
    #expect(CorralTalkKey.allCases.map(\.title) == ["⌃⌥V", "⌃⌥M", "⌃⇧V", "Off"])
    let v = CorralTalkKey.controlOptionV.carbon
    #expect(v?.keyCode == UInt32(kVK_ANSI_V))
    #expect(v?.modifiers == UInt32(controlKey | optionKey))
    #expect(CorralTalkKey.controlOptionM.carbon?.keyCode == UInt32(kVK_ANSI_M))
    #expect(CorralTalkKey.controlShiftV.carbon?.modifiers == UInt32(controlKey | shiftKey))
    #expect(CorralTalkKey.off.carbon == nil)
    for talk in CorralTalkKey.allCases {
        for summon in CorralSummonKey.allCases {
            guard let t = talk.carbon, let s = summon.carbon else { continue }
            #expect(t.keyCode != s.keyCode || t.modifiers != s.modifiers, "\(talk.title) is \(summon.title)")
        }
    }
}

@Test("TP-VOICE-03 holding the shortcut opens the bar, so the indicator shows; held again, it stays open with the draft")
func talkOpensTheBar() {
    var bar = CorralPromptBarState()
    #expect(bar.heldToTalk() == .edited)
    #expect(bar.isOpen)
    _ = bar.edit(text: "draft", cursor: 5)
    #expect(bar.heldToTalk() == .none)
    #expect(bar.isOpen && bar.text == "draft", "unlike the summon key, it never closes the bar")
}

@Test("TP-VOICE-05 a denied microphone reaches the bar as that, not as words")
@MainActor func deniedIsTyped() async {
    let fake = FakeSpeech()
    fake.startError = .microphoneDenied
    let voice = CorralVoiceSession(engine: fake)
    var failures: [CorralSpeechError] = []
    voice.onFailure = { failures.append($0) }
    await voice.press()
    #expect(failures == [.microphoneDenied])
    #expect(!voice.micInUse)
}

@Test("TP-VOICE-05 the bar's line says how to allow the microphone, with a button to System Settings")
func deniedLineOpensSettings() {
    var bar = CorralPromptBarState()
    _ = bar.open(naming: nil)
    let why = CorralSpeechError.microphoneDenied.message
    bar.voiceNeedsMicrophone(why)
    #expect(bar.message == .needsMicrophone(why))
    let line = CorralPromptBarRoot.lineContent(message: bar.message, error: nil)
    #expect(line?.text == why)
    #expect(line?.isError == true)
    #expect(line?.opensSettings == true)
    #expect(CorralPromptBarRoot.lineContent(message: .refused("x"), error: nil)?.opensSettings == false)
    _ = bar.edit(text: "x", cursor: 1)
    #expect(bar.message == nil)
}

@Test("TP-VOICE-05 only a denied microphone points to System Settings, at the Microphone pane")
func settingsLink() {
    #expect(CorralSpeechError.microphoneDenied.settings?.absoluteString
        == "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
    #expect(CorralSpeechError.noAudioFormat.settings == nil)
    #expect(CorralSpeechError.languageUnsupported("tlh").settings == nil)
    #expect(CorralSpeechError.failed("x").settings == nil)
}
