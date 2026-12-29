import XCTest

/// Walks through the app the way a listener would and keeps a picture of each screen.
final class AnoraUITests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = true
        app.launchArguments = ["-askedDiscord", "YES", "-askedToSignIn", "YES"]
        app.launch()
    }

    private func shot(_ name: String) {
        let picture = XCTAttachment(screenshot: app.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    /// Slowly down the middle of the screen, still before letting go; 0 is the top and 1 the bottom.
    private func drag(from: Double, to: Double) {
        let start = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: from)), end = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: to))
        start.press(forDuration: 0.05, thenDragTo: end, withVelocity: .slow, thenHoldForDuration: 0.3)
        sleep(1)
    }

    /// YouTube can refuse a data centre's address; that isn't a failure here.
    private func closeRefusal() {
        if app.alerts.firstMatch.waitForExistence(timeout: 8) { app.alerts.firstMatch.buttons["OK"].tap() }
        sleep(1)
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
        app.navigationBars.buttons.firstMatch.tap()
        sleep(1)
        XCTAssert(element("top-pick").isHittable, "Going back from the playlist didn't work")
        app.swipeUp()
        sleep(1)
        shot("2 Small mini player")
        app.swipeDown()
        sleep(1)
        shot("2 Large mini player")
        // One swipe doesn't always bring the whole tab bar back; tapping what's left of it does.
        if !app.tabBars.buttons["New"].waitForExistence(timeout: 3) { app.tabBars.buttons["Home"].tap() }
        app.tabBars.buttons["New"].tap()
        XCTAssert(element("card-album").waitForExistence(timeout: 30), "New didn't load")
        sleep(3)
        shot("3 New")
        element("card-album").tap()
        XCTAssert(element("track").waitForExistence(timeout: 30), "The album didn't load")
        app.buttons["track"].firstMatch.tap()
        closeRefusal()
        shot("3 Album, playing")
        app.tabBars.buttons["Radio"].tap()
        shot("4 Radio")
        app.tabBars.buttons["Library"].tap()
        shot("5 Library")
    }

    /// One tap opens one page, also from a page the Library opened. The server is .github/navidrome.py.
    func testNavidrome() {
        app.tabBars.buttons["Library"].tap()
        app.buttons["Navidrome"].firstMatch.tap()
        let server = element("navidrome-server")
        XCTAssert(server.waitForExistence(timeout: 10), "The Navidrome form didn't open")
        server.tap()
        server.typeText("127.0.0.1:4533")
        let user = app.textFields["Username"], password = app.secureTextFields["Password"]
        user.tap()
        user.typeText("test")
        password.tap()
        password.typeText("test\n")
        let album = element("card-album")
        XCTAssert(album.waitForExistence(timeout: 20), "The server's music didn't load")
        sleep(2)
        shot("6 Navidrome")
        album.tap()
        XCTAssert(element("track").waitForExistence(timeout: 10), "One tap didn't open the album")
        sleep(1)
        shot("6 Navidrome album")
        // Each row's More button carries the same identifier.
        app.buttons.matching(NSPredicate(format: "identifier == 'track' AND label CONTAINS 'Server Song 1'")).firstMatch.tap()
        sleep(4)
        XCTAssertFalse(app.alerts.firstMatch.exists, "The server's song didn't play")
        shot("6 Navidrome playing")
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssert(album.waitForExistence(timeout: 5), "Going back didn't show the server's music")
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssert(app.buttons["Spotify Playlists"].firstMatch.waitForExistence(timeout: 5), "Going back twice didn't show the Library")
    }

    /// The widget on the Home Screen shows the song and its button works.
    func testWidget() {
        app.tabBars.buttons["Library"].tap()
        app.buttons["Navidrome"].firstMatch.tap()
        if element("navidrome-server").waitForExistence(timeout: 5) {
            element("navidrome-server").tap()
            element("navidrome-server").typeText("127.0.0.1:4533")
            app.textFields["Username"].tap()
            app.textFields["Username"].typeText("test")
            app.secureTextFields["Password"].tap()
            app.secureTextFields["Password"].typeText("test\n")
        }
        XCTAssert(element("card-album").waitForExistence(timeout: 20), "The server's music didn't load")
        element("card-album").tap()
        XCTAssert(element("track").waitForExistence(timeout: 10))
        app.buttons.matching(NSPredicate(format: "identifier == 'track' AND label CONTAINS 'Server Song 1'")).firstMatch.tap()
        sleep(3)
        XCUIDevice.shared.press(.home)
        let home = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        sleep(2)
        home.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.72)).press(forDuration: 2)
        sleep(1)
        keep("18 Home Screen")
        if home.buttons["Edit"].waitForExistence(timeout: 5) { home.buttons["Edit"].tap() }
        if home.buttons["Add Widget"].waitForExistence(timeout: 5) { home.buttons["Add Widget"].tap() }
        let search = home.searchFields.firstMatch
        guard search.waitForExistence(timeout: 15) else { keep("18 No gallery"); print(home.debugDescription); return XCTFail("The list of widgets didn't open") }
        search.tap()
        search.typeText("Anora")
        sleep(3)
        keep("18 Widgets")
        let found = home.collectionViews.cells.matching(NSPredicate(format: "label CONTAINS 'Anora'")).firstMatch
        if found.waitForExistence(timeout: 5) { found.tap() } else { home.staticTexts["Anora"].firstMatch.tap() }
        sleep(3)
        keep("18 Widget sizes")
        let add = home.buttons.matching(NSPredicate(format: "label CONTAINS 'Add Widget'")).firstMatch
        guard add.waitForExistence(timeout: 5) else { print(home.debugDescription); return XCTFail("The widget couldn't be added") }
        add.tap()
        sleep(2)
        XCUIDevice.shared.press(.home)
        let song = home.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Server Song'")).firstMatch
        let shown = song.waitForExistence(timeout: 15)
        keep("18 Widget")
        if !shown { print(home.debugDescription) }
        XCTAssert(shown, "The widget doesn't show the song")
        let pause = home.buttons["Pause"].firstMatch
        XCTAssert(pause.exists, "The widget has no pause button")
        if pause.exists { pause.tap() }
        XCTAssert(home.buttons["Play"].firstMatch.waitForExistence(timeout: 10), "The widget's button did nothing")
        keep("18 Widget, paused")
    }

    /// The first start offers to sign in, on each service's own page.
    func testSignIn() {
        app.terminate()
        app.launchArguments = ["-askedDiscord", "YES", "-askedToSignIn", "NO"]
        app.launch()
        XCTAssert(element("sign-in-youtube").waitForExistence(timeout: 20), "The sign-in screen didn't open")
        shot("30 Sign in")
        for service in ["youtube", "spotify"] {
            element("sign-in-\(service)").tap()
            let field = app.webViews.textFields.firstMatch
            XCTAssert(field.waitForExistence(timeout: 40), "No sign-in page for \(service)")
            sleep(2)
            shot("30 Sign in to \(service)")
            app.buttons["Cancel"].firstMatch.tap()
            sleep(1)
        }
        element("sign-in-lastfm").tap()
        // A build with Anora's own key asks for a name and password instead.
        if element("lastfm-key").waitForExistence(timeout: 5) {
            element("lastfm-key").tap()
            element("lastfm-key").typeText("abc")
            element("lastfm-secret").tap()
            element("lastfm-secret").typeText("abc\n")
            XCTAssert(app.staticTexts["A Last.fm API key and shared secret are each 32 letters and digits"].waitForExistence(timeout: 10), "A wrong key wasn't explained")
        } else {
            XCTAssert(element("lastfm-password").exists, "No fields for Last.fm")
        }
        shot("30 Last.fm")
        app.buttons["Not Now"].firstMatch.tap()
        XCTAssert(element("top-pick").waitForExistence(timeout: 40), "Home didn't load")
    }

    /// A misspelt icon is an empty space, and nothing else reports it.
    /// The phrases reach the system: Apple's Shortcuts app lists them.
    func testSiri() {
        let shortcuts = XCUIApplication(bundleIdentifier: "com.apple.shortcuts")
        shortcuts.launch()
        sleep(5)
        for name in ["Continue", "Get Started"] where shortcuts.buttons[name].exists { shortcuts.buttons[name].tap(); sleep(2) }
        let listed = shortcuts.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Anora'")).firstMatch
        // It opens on the person's own shortcuts; the apps' are one page back.
        if !listed.waitForExistence(timeout: 10), shortcuts.buttons["BackButton"].exists { shortcuts.buttons["BackButton"].tap() }
        let there = listed.waitForExistence(timeout: 10)
        keep("12 Shortcuts")
        XCTAssert(there, "The Shortcuts app doesn't list Anora")
        // A simulator may have no Siri, so this only leaves a picture.
        let options = XCTExpectedFailure.Options()
        options.isStrict = false
        XCTExpectFailure("Siri may be missing here", options: options) {
            XCUIDevice.shared.siriService.activate(voiceRecognitionText: "Skip 10 seconds in Anora")
            sleep(8)
            keep("13 Siri")
        }
    }

    /// The whole screen, also when another app is in front.
    private func keep(_ name: String) {
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    func testIcons() {
        for name in ["play.circle", "waveform.circle", "dot.radiowaves.left.and.right", "airplay.audio", "headphones", "quote.bubble", "list.bullet", "repeat.1", "infinity", "speaker.wave.3.fill", "square.and.arrow.up.fill", "star.slash.fill",
                     "plus.circle.fill", "minus.circle.fill", "badge.plus.radiowaves.right", "music.microphone", "square.stack", "music.note.square.stack.fill",
                     "text.line.first.and.arrowtriangle.forward", "text.line.last.and.arrowtriangle.forward",
                     "arrow.clockwise", "arrow.down.circle", "chevron.right", "desktopcomputer", "e.square.fill", "folder.badge.plus", "house.fill", "iphone", "line.3.horizontal", "music.note", "music.note.list", "music.note.square.stack", "play.circle.fill", "play.fill", "server.rack", "square.grid.2x2.fill", "square.on.square", "text.quote", "wifi.exclamationmark"] {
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

    /// The menu on the song's name, then both ways the words of lyrics can move. Watch the film for these.
    func testNameMenuAndWordStyles() {
        app.tabBars.buttons["Library"].tap()
        app.buttons["Navidrome"].firstMatch.tap()
        if element("navidrome-server").waitForExistence(timeout: 5) {
            element("navidrome-server").tap()
            element("navidrome-server").typeText("127.0.0.1:4533")
            app.textFields["Username"].tap()
            app.textFields["Username"].typeText("test")
            app.secureTextFields["Password"].tap()
            app.secureTextFields["Password"].typeText("test\n")
        }
        XCTAssert(element("card-album").waitForExistence(timeout: 20), "The server's music didn't load")
        element("card-album").tap()
        XCTAssert(element("track").waitForExistence(timeout: 10))
        // The row's "More" button goes by the same name.
        app.buttons.matching(NSPredicate(format: "identifier == 'track' AND label != 'More'")).firstMatch.tap()
        closeRefusal()
        element("mini-player").tap()
        XCTAssert(element("play-pause").waitForExistence(timeout: 5), "Now Playing didn't open")
        sleep(2)
        let ways = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Go to Artist'")).firstMatch
        for turn in 1...2 {
            element("song-name").tap()
            XCTAssert(ways.waitForExistence(timeout: 3), "The name has no menu")
            sleep(1)
            shot("20 Name menu \(turn)")
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)).tap()
            shot("20 Name menu closed \(turn)")
            sleep(2)
        }
        let before = element("song-name").label
        element("song-name").swipeLeft()
        sleep(2)
        XCTAssertNotEqual(element("song-name").label, before, "Swiping the name didn't change the song")
        element("song-name").swipeRight()
        sleep(2)
        XCTAssertEqual(element("song-name").label, before, "Swiping back didn't bring the song back")
        app.buttons["Lyrics"].firstMatch.tap()
        sleep(25)
        shot("21 Bounce")
        drag(from: 0.085, to: 0.8)
        app.tabBars.buttons["Home"].tap()
        app.buttons["Settings"].firstMatch.tap()
        let style = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Word Style'")).firstMatch
        for _ in 0..<8 where !style.isHittable { app.swipeUp() }
        shot("22 Word Style")
        style.tap()
        app.buttons["Slide"].firstMatch.tap()
        sleep(1)
        shot("22 Slide chosen")
        element("mini-player").tap()
        if !element("lyrics").waitForExistence(timeout: 3) { app.buttons["Lyrics"].firstMatch.tap() }
        sleep(12)
        shot("23 Slide")
        element("song-name").tap()
        XCTAssert(ways.waitForExistence(timeout: 3), "The name has no menu over the lyrics")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7)).tap()
        sleep(2)
        element("song-name").tap()
        ways.tap()
        XCTAssert(element("play-pause").waitForNonExistence(timeout: 5), "Go to Artist didn't leave the player")
        sleep(2)
        shot("24 Artist from the name")
    }

    /// Two singers, one of them on the right, and adlibs.
    func testDuet() {
        app.tabBars.buttons["Search"].tap()
        let field = app.searchFields.firstMatch
        XCTAssert(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText("Playboi Carti Rather Lie\n")
        XCTAssert(element("track").waitForExistence(timeout: 30), "Search found nothing")
        app.buttons["track"].firstMatch.tap()
        closeRefusal()
        element("mini-player").tap()
        XCTAssert(element("play-pause").waitForExistence(timeout: 5), "Now Playing didn't open")
        app.buttons["Lyrics"].firstMatch.tap()
        sleep(8)
        for page in 1...3 {
            shot("17 Duet \(page)")
            if element("lyrics").exists { element("lyrics").swipeUp() }
            sleep(1)
        }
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
        // Now and then the simulator's sound device won't open, and no song starts.
        for _ in 0..<3 where !element("mini-player").isEnabled {
            app.buttons["track"].firstMatch.tap()
            closeRefusal()
        }
        shot("8 Mini player")
        element("mini-player").tap()
        XCTAssert(element("play-pause").waitForExistence(timeout: 5), "Now Playing didn't open")
        sleep(2)
        shot("9 Now Playing")
        // Past both ends of the volume, for the film.
        for x in [0.99, 0.01] {
            element("volume").coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                .press(forDuration: 0.1, thenDragTo: element("volume").coordinate(withNormalizedOffset: CGVector(dx: x, dy: 0.5)), withVelocity: .slow, thenHoldForDuration: 0.6)
            sleep(1)
        }
        let playing = element("play-pause")
        drag(from: 0.35, to: 0.5)
        XCTAssert(playing.exists, "A short pull closed the player")
        playing.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            .press(forDuration: 0.2, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)), withVelocity: .fast, thenHoldForDuration: 0)
        sleep(1)
        XCTAssert(playing.exists, "Dragging from a button closed the player")
        drag(from: 0.35, to: 0.8)
        XCTAssert(playing.waitForNonExistence(timeout: 5), "A long pull didn't close the player")
        XCTAssert(element("mini-player").isHittable, "The mini player didn't come back")
        shot("9 Pulled down")
        element("mini-player").tap()
        XCTAssert(playing.waitForExistence(timeout: 5), "Now Playing didn't open again")
        sleep(1)
        for skip in 0..<5 {
            let before = element("song-name").label
            switch skip {
            case 0..<3: element("next-song").tap()
            case 3: element("song-name").swipeLeft()
            default:
                app.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.35))
                    .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.1, dy: 0.35)))
            }
            sleep(2)
            XCTAssertNotEqual(element("song-name").label, before, "Skip \(skip) didn't change the song")
            closeRefusal()
            XCTAssert(playing.exists, "The message about a song closed the player")
        }
        element("song-name").tap()
        sleep(1)
        shot("9 Where the song leads")
        XCTAssert(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Go to Artist'")).firstMatch.exists, "The name has no menu")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.12)).tap()
        sleep(1)
        shot("9 Two songs on")
        app.buttons["Lyrics"].firstMatch.tap()
        sleep(4)
        shot("10 Lyrics")
        sleep(16)
        shot("10 Lyrics later")
        // While a song plays the controls have left by now; a tap between two lines brings them back.
        if !app.buttons["Queue"].exists {
            let line = element("lyrics").buttons.allElementsBoundByIndex.first { (0.3...0.7).contains($0.frame.maxY / app.frame.height) }
            if let line {
                line.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 1)).withOffset(CGVector(dx: 0, dy: -10)).tap()
            } else {
                element("lyrics").tap()
            }
            XCTAssert(app.buttons["Queue"].firstMatch.waitForExistence(timeout: 3), "A tap between the lyrics didn't bring the controls")
            shot("10 Lyrics, controls back")
        }
        app.buttons["Queue"].firstMatch.tap()
        sleep(2)
        shot("11 Queue")
        let handles = app.descendants(matching: .any).matching(identifier: "move-song")
        if handles.count > 2 {
            let moved = handles.element(boundBy: 0).label
            handles.element(boundBy: 0).press(forDuration: 0.2, thenDragTo: handles.element(boundBy: 2), withVelocity: .slow, thenHoldForDuration: 0.5)
            sleep(1)
            shot("11 Queue, first song moved down")
            XCTAssertEqual(handles.element(boundBy: 2).label, moved, "Dragging a song in the queue didn't move it")
        }
        if handles.count > 0 {
            let queue = element("queue")
            queue.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.6))
                .press(forDuration: 0.05, thenDragTo: queue.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.75)), withVelocity: .slow, thenHoldForDuration: 0.2)
            sleep(1)
            shot("11 Queue, pulled a little")
            XCTAssertLessThanOrEqual(app.staticTexts["Continue Playing"].firstMatch.frame.maxY, handles.element(boundBy: 0).frame.minY + 1, "The queue's heading lies over its songs")
        }
        element("queue").swipeDown()
        sleep(1)
        XCTAssert(playing.exists, "Scrolling the queue closed the player")
        // By the bar at the top: the song's name may have scrolled along with the queue.
        drag(from: 0.085, to: 0.8)
        XCTAssert(playing.waitForNonExistence(timeout: 5), "Pulling by the bar didn't close the player")
        element("mini-player").tap()
        XCTAssert(element("close-player").waitForExistence(timeout: 5))
        sleep(1)
        element("close-player").tap()
        XCTAssert(playing.waitForNonExistence(timeout: 5), "The bar at the top didn't close the player")
        XCTAssert(element("mini-player").isHittable)
    }
}
