import Foundation
import Testing
@testable import SortaKit

struct HistoryContractTests {
    @Test func backendUndoEligibilityOverridesCommittedStatus() throws {
        let data = Data(#"{"protocol_version":1,"request_id":"history","seq":1,"event":"completed","result":{"id":"previous","root":"/tmp","status":"committed","operations":[],"operation_count":1,"can_undo":false,"is_undone":true}}"#.utf8)
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let response = try decoder.decode(EngineResponse.self, from: data)
        let transaction = try response.decodeResult(TransactionRecord.self)
        #expect(transaction.canUndo == false)
        #expect(transaction.displayStatus == "Undone")
    }
}
