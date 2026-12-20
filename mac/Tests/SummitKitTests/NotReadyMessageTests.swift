// [fixlib] QA bug 1: Settings › Library & Devices showed only "Can't reach summit.invalid." when it loaded before the
// library database was open. The app never goes to the network: without the in-process data source every call says
// in plain words that the database isn't open yet, and the placeholder host never reaches a message.
import Foundation
import Testing
@testable import SummitKit

@Test func callsBeforeTheDatabaseOpensNeverNameThePlaceholderHost() async {
    let api = APIClient()   // no local routes installed yet (the launch race)
    do {
        _ = try await api.syncSettings()
        Issue.record("syncSettings answered without a data source")
    } catch {
        let m = error.summitMessage
        #expect(!m.contains("summit.invalid"), "\(m)")
        #expect(m.contains("isn't open yet"), "\(m)")
    }
    do {
        _ = try await api.syncDeviceList()
        Issue.record("syncDeviceList answered without a data source")
    } catch {
        #expect(!error.summitMessage.contains("summit.invalid"), "\(error.summitMessage)")
    }
    #expect(!SummitError.unreachable(server: api.hostLabel).message.contains("summit.invalid"))
}
