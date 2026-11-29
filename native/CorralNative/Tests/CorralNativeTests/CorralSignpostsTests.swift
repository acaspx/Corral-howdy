// The performance signposts (docs/04 §7, TP-PERF-04): the summon interval runs from the hotkey
// opening the prompt bar to its field taking the keyboard. Ending one that never began does
// nothing, and a second press before the field is ready starts the interval again rather than
// leaving two open.
import Testing
@testable import CorralNative

@MainActor
@Suite(.serialized)
struct CorralSignpostsTests {
    init() {
        CorralSignposts.reset()
    }

    @Test func tp_perf_04_ending_a_summon_that_never_began_does_nothing() {
        #expect(!CorralSignposts.summonEnded())
    }

    @Test func tp_perf_04_a_summon_ends_once() {
        CorralSignposts.summonStarted()
        #expect(CorralSignposts.summonEnded())
        #expect(!CorralSignposts.summonEnded(), "the field taking focus again isn't another summon")
    }

    @Test func tp_perf_04_a_second_press_restarts_it() {
        CorralSignposts.summonStarted()
        CorralSignposts.summonStarted()
        #expect(CorralSignposts.summonEnded())
        #expect(!CorralSignposts.summonEnded(), "one interval, not two")
    }

    @Test func tp_perf_04_the_names_the_nightly_measures() {
        #expect(CorralSignposts.subsystem == "com.studioacas.corral")
        #expect(CorralSignposts.category == "performance")
    }
}
