// CorralLinkedStatusTests.swift: TP-LINK-08, the Swift side of a linked app's status (decided
// 2026-12-02). Corral can't see what consumer Muse or your dot is doing, so you set it from the
// right-click menu. Rust keeps it for a day and sends it with the linked apps
// (Fixtures/bridge/roster-linked-status-v1.json); Swift draws it on the drop and the card.
import Testing
import Foundation
@testable import CorralNative

private func fixture(_ name: String) throws -> Data {
    let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    return try Data(contentsOf: root.appendingPathComponent("Fixtures/bridge/\(name)"))
}

private func sameJSON(_ a: Data, _ b: Data) throws -> Bool {
    let x = try JSONSerialization.jsonObject(with: a) as? NSDictionary
    let y = try JSONSerialization.jsonObject(with: b) as? NSDictionary
    return x != nil && x == y
}

private let museDrop = #"{"id":"muse","name":"Muse","monogram":"Mu","status":"available","linked":"Muse"}"#

private func roster(_ agent: String, links: String) -> Result<CorralRoster, CorralRoster.DecodeError> {
    CorralRoster.decode(Data(#"{"v":1,"hidden":0,"agents":[\#(agent)],"links":\#(links)}"#.utf8))
}

@Test("TP-LINK-08 the roster carries each linked app's status, as Rust sends it")
func rosterCarriesLinkedStatus() throws {
    let r = try CorralRoster.decode(fixture("roster-linked-status-v1.json")).get()
    #expect(r.links.museStatus == .working)
    #expect(r.links.dotStatus == .waitingOnYou)
    #expect(r.agents.map(\.linkedStatus) == [.working, .waitingOnYou])
    #expect(r.agents.map(\.status) == [.available, .available], "Corral still runs nothing there")
    #expect(r.agents.map(\.shownStatus) == [.working, .needsYou])
}

@Test("TP-LINK-08 a status this build doesn't know is no status, and the roster still shows")
func unknownLinkedStatusIsNone() throws {
    let r = try roster(museDrop, links: #"{"muse":true,"museStatus":"asleep"}"#).get()
    #expect(r.links.museStatus == nil)
    #expect(r.agents[0].linkedStatus == nil)
    #expect(r.agents[0].shownStatus == .available)
    #expect(roster(museDrop, links: #"{"muse":true,"museStatus":"working","until":1}"#) == .failure(.malformed),
            "unknown keys still reject the roster")
}

@Test("TP-LINK-08 only a linked drop takes a status")
func onlyLinkedDropsTakeAStatus() throws {
    let r = try roster(#"{"id":"muse","name":"Muse","monogram":"Mu","status":"available"}"#,
                       links: #"{"muse":true,"museStatus":"working"}"#).get()
    #expect(r.agents[0].linkedStatus == nil)
    #expect(r.agents[0].shownStatus == .available)
}

@Test("TP-LINK-08 the card says the status is yours, and still only opens the app")
func linkedCardShowsYourStatus() {
    let m = CorralCardModel(agentName: "Muse", card: nil, linkedApp: "Muse", linkedStatus: .waitingOnYou)
    #expect(m.status == "Waiting on you, as you set it · Not managed by Corral")
    #expect(m.buttons == [.open("Muse")])
    #expect(m.fieldPlaceholder == nil)
    let none = CorralCardModel(agentName: "Muse", card: nil, linkedApp: "Muse")
    #expect(none.status == "Not managed by Corral")
}

@Test("TP-LINK-08 VoiceOver says the status is yours")
func linkedStatusSpoken() {
    #expect(CorralLinkedStatus.working.spoken == "working, as you set it")
    #expect(CorralLinkedStatus.waitingOnYou.spoken == "waiting on you, as you set it")
    #expect(CorralLinkedStatus.done.spoken == "done, as you set it")
}

@Test("TP-LINK-08 the menu sets and clears each shown app's status")
func linkedMenuSetsStatus() {
    let m = CorralLinkedMenuModel(links: CorralLinks(muse: true, dot: nil, museStatus: .working))
    #expect(m.museStatus?.map(\.title) == ["Working", "Waiting on you", "Done", "Clear status"])
    #expect(m.museStatus?.map(\.checked) == [true, false, false, false])
    #expect(m.museStatus?[1].intent == .setLinkedStatus(id: "muse", status: "waitingOnYou"))
    #expect(m.museStatus?[3].intent == .setLinkedStatus(id: "muse", status: nil))
    #expect(m.dotStatus == nil, "no status for a hidden app")

    let bare = CorralLinkedMenuModel(links: CorralLinks(muse: false, dot: "ring"))
    #expect(bare.museStatus == nil)
    #expect(bare.dotStatus?.map(\.title) == ["Working", "Waiting on you", "Done"], "nothing to clear")
    #expect(bare.dotStatus?[2].intent == .setLinkedStatus(id: "dot", status: "done"))
}

@Test("TP-LINK-08 the menu's choice goes to Rust as the fixture says")
func setLinkedStatusMatchesFixture() throws {
    let sent = try #require(CorralIntentWire.encode(.setLinkedStatus(id: "muse", status: "waitingOnYou")))
    #expect(try sameJSON(sent, fixture("intent-set-linked-status-v1.json")))
    let clear = try #require(CorralIntentWire.encode(.setLinkedStatus(id: "dot", status: nil)))
    #expect(try sameJSON(clear, Data(#"{"v":1,"intent":{"kind":"setLinkedStatus","id":"dot"}}"#.utf8)))
}
