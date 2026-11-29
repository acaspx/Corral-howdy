// The corral's log (TP-LOG-01): what the card controller logs goes to the unified log, where the
// nightly reads it (`log show`). A line names what was sent, never what the user typed: a task's
// prompt, a deny note or edited arguments never reach the log.
import Testing
@testable import CorralNative

@MainActor
struct CorralLogTests {
    @Test func tp_log_01_a_sent_intent_is_logged_by_its_kind_only() {
        let secret = "Draft the merger memo for Acme"
        let lines = [
            CorralCardController.logLine(sent: .deployTask(id: "grok", prompt: secret)),
            CorralCardController.logLine(sent: .denyCheckpoint(id: "grok", checkpoint: "c1", note: secret)),
            CorralCardController.logLine(sent: .editCheckpoint(id: "grok", checkpoint: "c1",
                                                               changes: ["path": secret])),
        ]
        #expect(lines == ["card sent deployTask", "card sent denyCheckpoint", "card sent editCheckpoint"])
        for line in lines {
            #expect(!line.contains("Acme"))
        }
    }

    @Test func tp_log_01_the_log_is_the_corral_s_own() {
        #expect(CorralLog.subsystem == "com.studioacas.corral")
        #expect(CorralLog.category == "corral")
    }
}
