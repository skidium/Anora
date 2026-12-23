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

    /// A misspelt icon is an empty space, and nothing else reports it.
    func testIcons() {
        for name in ["airplay.audio", "headphones", "quote.bubble", "list.bullet", "repeat.1", "infinity", "speaker.wave.3.fill", "square.and.arrow.up.fill", "star.slash.fill",
                     "plus.circle.fill", "minus.circle.fill", "badge.plus.radiowaves.right", "music.microphone", "square.stack", "music.note.square.stack.fill",
                     "text.line.first.and.arrowtriangle.forward", "text.line.last.and.arrowtriangle.forward"] {
            XCTAssertNotNil(UIImage(systemName: name), "No icon is called \(name)")
        }
    }

    func testArtist() {
        app.tabBars.buttons["Search"].tap()
        let field = app.searchFields.firstMatch
        XCTAssert(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText("Ken Carson\n")
        XCTAssert(element("result-artist").waitForExistence(timeout: 30), "Search found no artist")
        element("result-artist").tap()
        let loaded = element("play-all").waitForExistence(timeout: 30)
        sleep(4)
        shot("12 Artist")
        XCTAssert(loaded, "The artist didn't load")
        app.swipeUp()
        sleep(1)
        shot("13 Artist, further down")
        for _ in 0..<5 { app.swipeUp() }
        sleep(1)
        shot("14 Artist, end")
    }

    func testArtistFromMenu() {
        app.tabBars.buttons["Search"].tap()
        let field = app.searchFields.firstMatch
        XCTAssert(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText("Radiohead Karma Police\n")
        XCTAssert(element("track").waitForExistence(timeout: 30), "Search found nothing")
        app.buttons["More"].firstMatch.tap()
        sleep(1)
        shot("15 Song menu")
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Go to Artist'")).firstMatch.tap()
        let loaded = element("play-all").waitForExistence(timeout: 30)
        sleep(2)
        shot("16 Artist from the menu")
        XCTAssert(loaded, "The artist didn't load from the menu")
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
        app.buttons["track"].firstMatch.tap()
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
        sleep(4)
        shot("10 Lyrics")
        sleep(16)
        shot("10 Lyrics later")
        // While a song plays the controls have left by now; a tap brings them back.
        if !app.buttons["Queue"].exists { element("lyrics").tap() }
        app.buttons["Queue"].firstMatch.tap()
        sleep(2)
        shot("11 Queue")
        element("close-player").tap()
        XCTAssert(element("mini-player").waitForExistence(timeout: 5))
    }
}
