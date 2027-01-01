import AppKit

// Exercise the real AppKit delegates and Rust ABI with a throwaway profile.
@MainActor
func smokeTest() {
    let dir = URL(fileURLWithPath: "/private/tmp", isDirectory: true).appendingPathComponent(UUID().uuidString)
    Prefs.root = dir
    defer { try? FileManager.default.removeItem(at: dir) }
    do {
        try Prefs.load()
        Prefs.values["language"] = "ja"
        Prefs.values["wrap"] = true
        try Prefs.save()
        Prefs.values = Prefs.defaults
        try Prefs.load()
        precondition(Prefs.language == "ja" && Prefs.bool("wrap"))
        let app = App.current
        app.applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
        precondition(app.editors.count == 1)
        let settings = Settings()
        settings.reload()
        settings.window?.contentView?.layoutSubtreeIfNeeded()
        precondition(settings.window?.title == "設定")
        let editor = app.editors[0]
        let source = editor.source
        precondition(editor.window?.toolbar?.items.count ?? 0 >= 8)
        source.insertText("🍎,名前\n1,東京\n", replacementRange: NSRange(location: 0, length: 0))
        precondition(editor.doc.text == "🍎,名前\n1,東京\n" && editor.doc.dirty)
        precondition(editor.doc.text.byteOffset(2) == 4 && editor.doc.text.utf16Offset(4) == 2)
        editor.setLayout(1)
        precondition(!editor.second!.usesRuler)
        editor.second!.insertText("xy", replacementRange: NSRange(location: 0, length: 2))
        precondition(source.string.hasPrefix("xy") && editor.doc.text == source.string)
        editor.perform("undo")
        precondition(source.string.hasPrefix("🍎") && editor.second!.string == source.string)
        editor.setFormat(.csv)
        editor.window?.contentView?.layoutSubtreeIfNeeded()
        precondition(editor.inspector.table.numberOfRows == 2 && editor.inspector.table.numberOfColumns == 3)
        precondition(editor.panes.arrangedSubviews.count == 2 && editor.switcher?.selectedIndex == 1)
        editor.perform("cell", ["row": 1, "column": 1, "text": "京都,大阪"])
        precondition(source.string.contains("\"京都,大阪\""))
        editor.perform("undo")
        precondition(source.string.contains("東京"))
        editor.perform("redo")
        precondition(source.string.contains("京都"))
        editor.setLayout(2)
        precondition(editor.scroll.superview == nil)
        editor.setLayout(0)
        precondition(editor.inspector.superview == nil)
        let downloads = dir.appendingPathComponent("Downloads", isDirectory: true)
        try FileManager.default.createDirectory(at: downloads, withIntermediateDirectories: false)
        for name in ["data.csv", "nisaba-sample-macos-arm64-installer.dmg", "フォルダ表示の確認用テキストファイル.txt"] {
            try Data().write(to: downloads.appendingPathComponent(name))
        }
        editor.showFolder(downloads)
        checkSidebar(editor, downloads)
        editor.showFolder(nil)
        let file = dir.appendingPathComponent("test.csv")
        try editor.doc.call("save", ["path": file.path])
        let saved = try String(contentsOf: file, encoding: .utf8)
        precondition(saved == source.string && !editor.doc.dirty)
        try "changed on disk".write(to: file, atomically: true, encoding: .utf8)
        source.insertText("!", replacementRange: NSRange(location: 0, length: 0))
        do {
            try editor.doc.call("save")
            fatalError("Overwrote external changes")
        } catch {}
        let second = app.add(Document(try Core.call("new")))
        precondition(second.window?.tabbedWindows?.count == 2)
        let text = second.source
        text.insertText("{\"a\":\"テスト\"}", replacementRange: NSRange(location: 0, length: 0))
        second.setFormat(.json)
        precondition(second.inspector.table.numberOfRows == 2)
        second.perform("value", ["row": 1, "text": "\"ok\""])
        precondition(text.string == "{\"a\":\"ok\"}")
        second.perform("format", ["count": 2, "flag": true])
        precondition(text.string.contains("\n"))
        second.setFormat(.markdown)
        text.insertText(
            "# 題名\n\n- [ ] test", replacementRange: NSRange(location: 0, length: text.string.utf16.count))
        second.inspector.refresh()
        let preview = second.inspector.preview
        let check = (preview.string as NSString).range(of: "☐")
        precondition(check.location != NSNotFound && preview.string.contains("題名"))
        let task = preview.textStorage!.attribute(.link, at: check.location, effectiveRange: nil)!
        _ = second.inspector.textView(preview, clickedOnLink: task, at: check.location)
        precondition(text.string.contains("[x]"))
        second.perform("undo")
        precondition(text.string.contains("[ ]"))
        let state = dir.appendingPathComponent("swift-recovery")
        app.checkpoint()
        precondition(FileManager.default.fileExists(atPath: state.appendingPathComponent("session.v1").path))
        let tsv = dir.appendingPathComponent("more.tsv")
        try "entry\tvalue\nx\t1".write(to: tsv, atomically: true, encoding: .utf8)
        app.open([tsv, tsv])
        precondition(app.editors.count == 3 && app.editors.last?.doc.format == .tsv)
        app.run("wrap", in: editor)
        precondition(!Prefs.bool("wrap") && !editor.source.textContainer!.widthTracksTextView)
        try parityTests(app, dir)
        for tab in app.editors { tab.window?.close() }
        precondition(app.editors.isEmpty)
        print("Swift AppKit + Rust integration passed")
    } catch { fatalError(error.localizedDescription) }
}

@MainActor
private func parityTests(_ app: App, _ dir: URL) throws {
    func wait(_ test: () -> Bool) {
        let until = Date().addingTimeInterval(5)
        while !test() && Date() < until { RunLoop.current.run(until: Date().addingTimeInterval(0.025)) }
        precondition(test(), "Timed out")
    }
    let markdown = app.add(Document(try Core.call("new")))
    markdown.source.insertText(
        String(repeating: "# Heading\n\nParagraph\n\n", count: 160),
        replacementRange: NSRange(location: 0, length: 0))
    markdown.setFormat(.markdown)
    markdown.window?.contentView?.layoutSubtreeIfNeeded()
    let rendered = markdown.inspector.preview
    rendered.layoutManager?.ensureLayout(for: rendered.textContainer!)
    rendered.sizeToFit()
    markdown.scroll.contentView.scroll(to: NSPoint(x: 0, y: 350))
    precondition(rendered.visibleRect.minY > 0)
    rendered.enclosingScrollView?.contentView.scroll(to: .zero)
    precondition(markdown.scroll.contentView.bounds.minY < 2)
    app.run("view.ruler", in: markdown)
    app.run("invisibles", in: markdown)
    markdown.window?.displayIfNeeded()
    precondition(markdown.scroll.hasHorizontalRuler && markdown.scroll.horizontalRulerView is ColumnRuler)
    let ruler = markdown.scroll.horizontalRulerView!
    precondition(!markdown.source.usesRuler && ruler.accessoryView == nil)
    precondition(ruler.frame.height == ruler.ruleThickness)
    precondition(markdown.scroll.verticalRulerView is LineNumbers)
    app.run("view.ruler", in: markdown)
    app.run("invisibles", in: markdown)
    markdown.window?.close()
    let missing = Set(CommandNames.names.keys).subtracting(app.shortcuts.defaults.keys)
    precondition(missing.isEmpty, "Missing \(missing)")
    let tsv = app.editors.last!
    if ProcessInfo.processInfo.environment["NISABA_TEST_SEERE"] == "1",
        ProcessInfo.processInfo.environment["NISABA_SEERE_DIR"] != nil
    {
        for action in ["original", "selection"] {
            try tsv.doc.call("send", ["action": action, "start": 0, "end": tsv.doc.text.utf8.count])
            var response: Fields
            repeat {
                RunLoop.current.run(until: Date().addingTimeInterval(0.05))
                response = try Core.call("sent", ["id": tsv.doc.id, "flag": action == "original"])
            } while response.flag("pending")
            precondition(!response.flag("legacy"))
            print("seere \(action) accepted")
        }
    }
    let panel = app.search
    panel.present(tsv, "find")
    panel.pattern.stringValue = "1"
    panel.substitution.stringValue = "20"
    panel.scope.selectItem(at: 2)
    panel.setScope()
    panel.column.stringValue = "2"
    panel.search()
    wait { panel.hits.count == 1 }
    panel.replaceCurrent()
    precondition(tsv.doc.text.hasSuffix("x\t20"))
    tsv.perform("undo")
    precondition(tsv.doc.text.hasSuffix("x\t1"))
    panel.scope.selectItem(at: 3)
    panel.setScope()
    panel.pattern.stringValue = "test"
    panel.search()
    wait { !panel.hits.isEmpty }
    panel.scope.selectItem(at: 4)
    panel.setScope()
    panel.directory.stringValue = dir.path
    panel.mask.stringValue = "*.tsv"
    panel.pattern.stringValue = "entry"
    panel.search()
    wait { panel.hits.count == 1 }
    let found = try Core.call("result", ["row": 0])
    precondition(found.int("id") == tsv.doc.id)
    panel.close()
    let target = app.add(Document(try Core.call("new")))
    let text = target.source
    target.recording = true
    text.insertText("林檎", replacementRange: NSRange(location: 0, length: 0))
    target.recording = false
    app.macros.present(target)
    app.macros.name.stringValue = "fruit"
    app.macros.key.selectItem(at: 4)
    app.macros.saveRecording()
    app.macros.close()
    precondition(app.library.count == 1 && target.steps.isEmpty)
    let id = app.library[0].string("id")
    precondition(app.shortcuts.owner("Ctrl+4") == id)
    target.play(id, count: 2)
    wait { target.playback == nil }
    precondition(text.string == "林檎林檎林檎")
    target.perform("undo")
    precondition(text.string == "林檎")
    try app.shortcuts.change("assign", id: "search.grep", keys: ["Ctrl+Shift+Y"])
    app.installMenu()
    precondition(app.shortcuts.owner("Ctrl+Shift+Y") == "search.grep")
    app.shortcuts.showWindow(nil)
    app.shortcuts.close()
    let path = dir.appendingPathComponent("keys-test.json").path
    try app.shortcuts.change("export", path: path)
    try app.shortcuts.change("resetAll")
    try app.shortcuts.change("import", path: path)
    precondition(app.shortcuts.owner("Ctrl+Shift+Y") == "search.grep")
    let restored = try Core.call("library", ["path": dir.path])
    precondition((restored["items"] as? [Fields])?.first?.string("id") == id)
    _ = try Core.call("macro", ["action": "delete", "row": 0, "name": id])
    app.run("view.splitBelow", in: target)
    precondition(!target.panes.isVertical && target.second != nil)
    let duplicate = app.add(target.doc, separate: true, view: target.snapshot)
    duplicate.source.insertText("!", replacementRange: NSRange(location: 0, length: 0))
    precondition(text.string == "!林檎")
    duplicate.window?.close()
    precondition(!target.doc.closed)
    target.perform("undo")
    precondition(text.string == "林檎")
    target.togglePin()
    precondition(target.pinned)
    target.togglePin()
    let input = app.add(Document(try Core.call("new", ["encoding": "CP932"])))
    input.source.insertText("麦\n麦", replacementRange: NSRange(location: 0, length: 0))
    let measured = try input.doc.call("metrics", ["start": 0, "end": 3, "count": 4])
    precondition(measured.int("encoded") == 2 && measured.int("chars") == 1)
    input.source.setSelectedRange(NSRange(location: 0, length: 0))
    input.navigate("edit.cursorDown")
    let savedRanges = input.source.inputRanges
    input.source.insertText("A", replacementRange: NSRange(location: NSNotFound, length: 0))
    precondition(input.doc.text == "A麦\nA麦", "\(savedRanges) \(input.doc.text)")
    input.perform("undo")
    precondition(input.doc.text == "麦\n麦")
    input.source.insertText("A\tQ\r\nZ", replacementRange: NSRange(location: 0, length: 3))
    input.source.selectRectangle(NSRange(location: 0, length: 6), left: 2, right: 3)
    input.source.insertText("B", replacementRange: NSRange(location: NSNotFound, length: 0))
    precondition(input.doc.text == "A B Q\r\nZ B")
    input.perform("undo")
    precondition(input.doc.text == "A\tQ\r\nZ")
    input.perform("undo")
    input.setFormat(.markdown)
    input.source.insertText("**name**\n\ntext", replacementRange: NSRange(location: 0, length: 3))
    input.toggleInline()
    let marks = try input.doc.call("marks")
    precondition(!(marks["marks"] as! [[Any]]).isEmpty)
    input.setFormat(.jsonl)
    input.source.insertText(
        "bad\n{\"n\":2}", replacementRange: NSRange(location: 0, length: input.doc.text.utf16.count))
    input.inspector.refresh()
    input.inspector.jsonCommand("json.issue")
    precondition(input.source.selectedRange().location < 3)
    let portable = try Settings.portable(includeKeys: true)
    let data = try JSONSerialization.jsonObject(with: portable) as! Fields
    let keymap = data["keymap"] as! Fields
    try app.shortcuts.bundledKeys(keymap, applyChanges: false)
    try app.shortcuts.bundledKeys(keymap, applyChanges: true)
    precondition(app.shortcuts.owner("Ctrl+Shift+Y") == "search.grep")
    precondition(!String(decoding: portable, as: UTF8.self).contains("seere_path"))
    _ = try Core.call("inspect", ["path": dir.path, "flag": true])
    let file = try Core.call("filesystem", ["action": "new", "path": dir.path, "name": "new.txt", "flag": true])
    precondition(FileManager.default.fileExists(atPath: file.string("path")))
    let stream = dir.appendingPathComponent("stream.csv")
    try String(repeating: "abc,123456789\n", count: 600000).write(to: stream, atomically: true, encoding: .utf8)
    app.open([stream])
    let large = app.editors.last!
    precondition(large.doc.streamed && large.doc.format == .csv)
    large.toggleLoading()
    precondition(!large.isLoading && large.inspector.table.numberOfRows > 0)
    large.perform("cell", ["row": 0, "column": 0, "text": "new"])
    precondition(large.doc.text.hasPrefix("new,"))
    large.perform("undo")
    large.toggleLoading()
    wait { large.doc.state.flag("complete") }
    large.perform("page", ["action": "last"])
    precondition(large.inspector.table.numberOfRows > 0)
    large.compare(large.doc, page: 0)
    let first = large.comparison!
    first.perform("cell", ["row": 0, "column": 0, "text": "changed"])
    precondition(first.doc.text.hasPrefix("changed,") && large.doc.state.int("start") > 0)
    precondition(large.doc.revision == first.doc.revision)
    first.perform("undo")
    precondition(large.panes.arrangedSubviews.count == 2 && large.comparisonSplit.arrangedSubviews.count == 2)
    large.splitCommand("view.single")
    precondition(large.comparison == nil && large.inspector.table.numberOfRows > 0)
    large.window?.close()
    let reopened = try Core.call("new")
    let state: Fields = [
        "tabs": [
            [
                "file": reopened,
                "view": ["id": 78, "group": 1, "others": [["group": 2, "front": true, "compare": 78]]] as Fields,
            ]
        ]
    ]
    let before = app.editors.count
    app.restoreViews(state)
    let restoredView = app.editors.last!
    precondition(app.editors.count == before + 2 && restoredView.doc.id == app.editors[before].doc.id)
    precondition(restoredView.comparison?.doc.id == restoredView.doc.id)
    precondition(app.active === restoredView)
    precondition(restoredView.window?.tabbedWindows?.count ?? 1 == 1)
    restoredView.source.insertText("test", replacementRange: NSRange(location: 0, length: 0))
    precondition(restoredView.comparison?.source.string == "test" && app.editors[before].source.string == "test")
}

@MainActor
private func checkSidebar(_ editor: Editor, _ folder: URL) {
    let split = editor.outer
    let window = editor.window!
    let content = window.contentView!
    content.layoutSubtreeIfNeeded()
    let list = editor.sidebar.documentView as! NSOutlineView
    // A wide outline can still truncate every name if its column stays at its minimum.
    func checkNames(fit: Bool) {
        list.layoutSubtreeIfNeeded()
        precondition(list.numberOfRows == 4)
        for index in 0..<list.numberOfRows {
            let row = list.view(atColumn: 0, row: index, makeIfNecessary: true) as! NSStackView
            let label = row.arrangedSubviews.last as! NSTextField
            let longName = [".dmg", ".txt"].contains { label.stringValue.hasSuffix($0) }
            precondition((label.frame.width >= label.intrinsicContentSize.width) == (fit || !longName))
        }
    }
    checkNames(fit: false)
    let initialColumn = list.tableColumns[0].width
    let initial = editor.sidebar.frame.width
    // Exercise AppKit's actual divider tracking slightly outside the visible hairline.
    let point = NSPoint(x: editor.sidebar.frame.maxX + 4, y: split.bounds.midY)
    let location = split.convert(point, to: nil)
    precondition(content.superview!.hitTest(location) === split)
    func mouse(_ type: NSEvent.EventType, _ dx: CGFloat) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: NSPoint(x: location.x + dx, y: location.y), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }
    let distance: CGFloat = 220
    let down = mouse(.leftMouseDown, 0)
    NSApp.postEvent(mouse(.leftMouseUp, distance), atStart: true)
    NSApp.postEvent(mouse(.leftMouseDragged, distance), atStart: true)
    split.mouseDown(with: down)
    content.layoutSubtreeIfNeeded()
    checkNames(fit: true)
    precondition(abs(list.tableColumns[0].width - initialColumn - distance) < 1)
    let expanded = editor.sidebar.frame.width
    precondition(abs(expanded - initial - distance) < 1)
    precondition(editor.snapshot.int("sidebarWidth") == Int(expanded))
    editor.showFolder(nil)
    editor.showFolder(folder)
    content.layoutSubtreeIfNeeded()
    checkNames(fit: true)
    precondition(editor.sidebar.frame.width == expanded)
    editor.sidebar.refresh()
    content.layoutSubtreeIfNeeded()
    checkNames(fit: true)
    editor.sidebar.scrollerStyle = .legacy
    split.setPosition(1, ofDividerAt: 0)
    content.layoutSubtreeIfNeeded()
    checkNames(fit: false)
    precondition(editor.sidebar.frame.width >= 160 && editor.sidebar.frame.width < initial)
    precondition(editor.sidebar.documentView!.frame.width <= editor.sidebar.contentSize.width)
    split.setPosition(split.bounds.width, ofDividerAt: 0)
    content.layoutSubtreeIfNeeded()
    checkNames(fit: true)
    precondition(editor.comparisonSplit.frame.width >= 320)
}
