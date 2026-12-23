import XCTest

/// Walks through the app the way a listener would and keeps a picture of each screen.
final class AnoraUITests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = true
        app.launch()
    }

    private func shot(_ name: String) {
        let picture = XCTAttachment(screenshot: app.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    private func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }

    func testTabs() {
        XCTAssert(element("top-pick").waitForExistence(timeout: 40), "Home didn't load")
        sleep(3)
        shot("1 Home")
        element("top-pick").tap()
        XCTAssert(element("play-all").waitForExistence(timeout: 30), "The playlist didn't load")
        sleep(2)
        shot("2 Playlist")
        app.tabBars.buttons["New"].tap()
        XCTAssert(element("card-album").waitForExistence(timeout: 30), "New didn't load")
        sleep(3)
        shot("3 New")
        app.tabBars.buttons["Radio"].tap()
        shot("4 Radio")
        app.tabBars.buttons["Library"].tap()
        shot("5 Library")
    }

    func testSearchAndPlay() {
        app.tabBars.buttons["Search"].tap()
        XCTAssert(element("category").waitForExistence(timeout: 30), "The categories didn't load")
        shot("6 Search")
        let field = app.searchFields.firstMatch
        XCTAssert(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("Radiohead Fake Plastic Trees\n")
        XCTAssert(element("track").waitForExistence(timeout: 30), "Search found nothing")
        sleep(2)
        shot("7 Results")
        element("track").buttons.firstMatch.tap()
        // YouTube can refuse a data centre's address, so this isn't a failure here.
        sleep(12)
        let refused = app.alerts.firstMatch
        if refused.exists {
            shot("8 Refused")
            refused.buttons["OK"].tap()
        }
        shot("8 Mini player")
        element("mini-player").tap()
        XCTAssert(element("play-pause").waitForExistence(timeout: 5), "Now Playing didn't open")
        sleep(2)
        shot("9 Now Playing")
        app.buttons["Lyrics"].firstMatch.tap()
        sleep(20)
        shot("10 Lyrics")
        app.buttons["Queue"].firstMatch.tap()
        sleep(2)
        shot("11 Queue")
        element("close-player").tap()
        XCTAssert(element("mini-player").waitForExistence(timeout: 5))
    }
}
