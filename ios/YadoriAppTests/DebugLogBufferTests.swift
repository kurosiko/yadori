import XCTest
@testable import Yadori

final class DebugLogBufferTests: XCTestCase {
    func testRingBufferEvictsOldestTruncatesLongMessagesAndClears() {
        var now: Int64 = 1000
        let buf = DebugLogBuffer(maxEntries: 3, clock: {
            now += 1
            return now
        })

        buf.append(tag: "t", level: "I", message: "one")
        buf.append(tag: "t", level: "I", message: "two")
        buf.append(tag: "t", level: "I", message: "three")
        buf.append(tag: "t", level: "W", message: String(repeating: "x", count: DebugLogBuffer.maxMessageChars + 20))

        let entries = buf.entries
        XCTAssertEqual(entries.count, 3)
        XCTAssertEqual(entries[0].message, "two")
        XCTAssertEqual(entries[1].message, "three")
        XCTAssertEqual(entries[2].message.count, DebugLogBuffer.maxMessageChars + 3)
        XCTAssertTrue(entries[2].message.hasSuffix("..."))

        buf.clear()
        XCTAssertTrue(buf.entries.isEmpty)
    }
}
