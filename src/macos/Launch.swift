import AppKit

@MainActor @_cdecl("nisaba_run")
func runNisaba() {
    let app = NSApplication.shared
    app.delegate = App.current
    #if DEBUG
        if App.isTesting {
            smokeTest()
            return
        }
    #endif
    app.setActivationPolicy(.regular)
    app.run()
}

@MainActor
final class App: NSObject, NSApplicationDelegate {
    static let current = App()
    #if DEBUG
        static let isTesting = CommandLine.arguments.dropFirst() == ["--nisaba-ui-test"]
    #else
        static let isTesting = false
    #endif
    var editors: [Editor] = []
    var library = [Fields]()
    lazy var shortcuts = ShortcutsPanel()
    lazy var macros = MacrosPanel()
    lazy var search = SearchPanel()
    let seere = Seere()
    var recentlyClosed = [(URL, Fields)]()

    private var settings: Settings?
    private var queued: [URL] = []
    private var ready = false
    private var recovery = false
    private var pending = false
    private var lastWrite = Date()
    private var terminating = false
    var views: [Editor] { editors + editors.compactMap(\.comparison) }
    var active: Editor? {
        NSApp.mainWindow?.windowController as? Editor ?? editors.last
    }

    func report(_ error: Error) {
        #if DEBUG
            if App.isTesting { fatalError(error.localizedDescription) }
        #endif
        let alert = NSAlert()
        alert.messageText = "nisaba"
        alert.informativeText = error.localizedDescription
        alert.runModal()
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        if ready { open(urls) } else { queued += urls }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        do { try Prefs.load() } catch { report(error) }
        NSWindow.allowsAutomaticWindowTabbing = true
        do {
            let result = try Core.call("library", ["path": Prefs.root?.path ?? ""])
            library = result["items"] as? [Fields] ?? []
            if !result.string("warning").isEmpty { report(Failure(result.string("warning"))) }
        } catch { report(error) }
        installMenu()
        var args = CommandLine.arguments.dropFirst().makeIterator()
        while let arg = args.next() {
            if arg.hasPrefix("-NS") || arg.hasPrefix("-Apple") {
                _ = args.next()
                continue
            }
            if !arg.hasPrefix("-") { queued.append(URL(fileURLWithPath: arg).standardizedFileURL) }
        }
        if let root = Prefs.root {
            do {
                let result = try Core.call("instance", ["path": root.path, "paths": queued.map(\.path)])
                if result.flag("forwarded") {
                    NSApp.terminate(nil)
                    return
                }
                if let warning = result["warning"] as? String { report(Failure(warning)) }
                if Prefs.bool("session") { try restore(root) }
            } catch { report(error) }
        }
        ready = true
        open(queued)
        queued = []
        if editors.isEmpty { newDocument() }
        if App.isTesting { return }
        seere.listen()
        NSApp.activate(ignoringOtherApps: true)
        Timer.scheduledTimer(
            timeInterval: 0.15, target: self, selector: #selector(tick), userInfo: nil, repeats: true)
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if ready && editors.isEmpty { newDocument() }
        return true
    }

    @objc private func tick() {
        guard !terminating else { return }
        seere.poll()
        if let paths = try? Core.call("poll")["paths"] as? [String] {
            open(paths.map { URL(fileURLWithPath: $0) })
            active?.window?.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        }
        if pending && Date().timeIntervalSince(lastWrite) >= Double(Prefs.number("checkpoint_seconds")) {
            checkpoint()
        }
    }

    func changed() { pending = true }

    private func restore(_ root: URL) throws {
        let state = try Core.call("restore", ["path": root.appendingPathComponent("swift-recovery").path])
        recovery = true
        restoreViews(state)
    }

    func restoreViews(_ state: Fields) {
        var selected = [Editor]()
        var front: Editor?
        var damaged = state.int("damaged")
        var owners = [Int: Editor]()
        var documents = [Int: Document]()
        var comparisons = [(Editor, Fields)]()
        for tab in state["tabs"] as? [Fields] ?? [] {
            guard let file = tab["file"] as? Fields else { continue }
            if tab.flag("rescued") { damaged += 1 }
            let view = tab["view"] as? Fields ?? [:]
            let document = Document(file)
            documents[view.int("id")] = document
            for snapshot in [view] + (view["others"] as? [Fields] ?? []) {
                let group = snapshot.int("group")
                let editor = add(document, separate: owners[group] == nil, view: snapshot, beside: owners[group])
                owners[group] = editor
                if snapshot.flag("selected") { selected.append(editor) }
                if snapshot.flag("front") { front = editor }
                if snapshot.int("compare") > 0 { comparisons.append((editor, snapshot)) }
            }
        }
        for (editor, view) in comparisons {
            if let other = documents[view.int("compare")] {
                editor.compare(other, page: view.int("comparePage"))
                if let source = editor.comparison?.source {
                    source.setSelectedRange(
                        NSRange(
                            location: max(0, min(view.int("compareOffset"), source.string.utf16.count)), length: 0)
                    )
                    source.scrollRangeToVisible(source.selectedRange())
                }
            }
        }
        for editor in selected { if let win = editor.window { win.tabGroup?.selectedWindow = win } }
        if let front {
            front.window?.makeKeyAndOrderFront(nil)
        } else if editors.indices.contains(state.int("active")) {
            editors[state.int("active")].window?.makeKeyAndOrderFront(nil)
        }
        if damaged > 0 {
            report(
                Failure(
                    L(
                        "一部の書類を完全に復元できませんでした。復旧データを確認してください。",
                        "Some documents could not be fully restored. Check recovery data.",
                        "部分文档未能完全恢复。", "일부 문서 복원에 실패했습니다.")))
        }
    }

    func checkpoint(clean: Bool = false, excluding: Set<Int> = []) {
        pending = false
        lastWrite = Date()
        guard recovery && Prefs.bool("session") else { return }
        var seen = excluding
        var groups = [ObjectIdentifier: Int]()
        var saved = [Int: [Fields]]()
        for e in editors {
            guard let win = e.window else { continue }
            let group = ObjectIdentifier(win.tabbedWindows?.first ?? win)
            if groups[group] == nil { groups[group] = groups.count }
            var view = e.snapshot
            view["group"] = groups[group]
            view["front"] = e === active
            view["selected"] = win.tabGroup?.selectedWindow === win
            saved[e.doc.id, default: []].append(view)
        }
        let tabs = editors.filter { seen.insert($0.doc.id).inserted }
        let snapshots = tabs.map { editor -> Fields in
            var views = saved[editor.doc.id] ?? [editor.snapshot]
            var view = views.removeFirst()
            view["others"] = views
            return view
        }
        do {
            _ = try Core.call(
                "checkpoint",
                [
                    "tabs": snapshots,
                    "row": tabs.firstIndex { $0.doc.id == active?.doc.id } ?? 0, "flag": clean,
                ])
        } catch { report(error) }
    }

    func settingsChanged(_ key: String) {
        if key == "language" { installMenu() }
        search.applySettings(key)
        if key == "session", let root = Prefs.root {
            if !recovery && Prefs.bool("session") {
                do { try restore(root) } catch { report(error) }
            }
            checkpoint()
        }
        for editor in editors {
            if key == "header" { editor.header = Prefs.bool("header") ? 1 : 0 }
            editor.configure()
        }
    }

    func showSettings() {
        if settings == nil { settings = Settings() }
        settings?.reload()
        settings?.showWindow(nil)
        settings?.window?.makeKeyAndOrderFront(nil)
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        var discard = Set<Int>()
        var checked = Set<Int>()
        for editor in editors where checked.insert(editor.doc.id).inserted {
            guard editor.confirmClose() else { return .terminateCancel }
            if editor.doc.dirty { discard.insert(editor.doc.id) }
        }
        terminating = true
        checkpoint(clean: true, excluding: discard)
        return .terminateNow
    }

    func remove(_ editor: Editor) {
        editors.removeAll { $0 === editor }
        if !editors.contains(where: { $0.doc.id == editor.doc.id }) {
            for e in editors where e.comparison?.doc.id == editor.doc.id { e.removeComparison() }
            if let url = editor.doc.url {
                recentlyClosed.append((url, editor.snapshot))
                if recentlyClosed.count > 24 { recentlyClosed.removeFirst() }
            }
            editor.doc.close()
        } else {
            editor.doc.closed = true
        }
        if !terminating { checkpoint() }
    }

    @discardableResult
    func add(_ doc: Document, separate: Bool = false, view: Fields = [:], beside: Editor? = nil) -> Editor {
        let previous = separate ? nil : (beside ?? active)
        let copy = editors.contains { $0.doc.id == doc.id }
        let editor = Editor(copy ? Document(viewOf: doc) : doc, view: view)
        editors.append(editor)
        if separate { editor.window?.tabbingMode = .disallowed }
        if let parent = previous?.window, let child = editor.window {
            parent.addTabbedWindow(child, ordered: .above)
        }
        editor.window?.makeKeyAndOrderFront(nil)
        if separate { editor.window?.tabbingMode = .automatic }
        editor.window?.makeFirstResponder(editor.source)
        changed()
        return editor
    }

    func newDocument(separate: Bool = false) {
        do {
            add(Document(try Core.call("new", ["encoding": Prefs.string("encoding")])), separate: separate)
        } catch { report(error) }
    }

    func choose(folder: Bool = false) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = folder
        panel.canChooseFiles = !folder
        panel.allowsMultipleSelection = !folder
        let encoding = NSPopUpButton()
        let options = Prefs.encodings + ["ISO-2022-JP"]
        if !folder {
            encoding.addItems(withTitles: [L("自動判定", "Automatic encoding", "自动检测", "자동 감지")] + options)
            panel.accessoryView = encoding
            panel.isAccessoryViewDisclosed = true
        }
        if panel.runModal() == .OK {
            let index = encoding.indexOfSelectedItem
            open(panel.urls, encoding: index > 0 ? options[index - 1] : "")
        }
    }

    func open(_ urls: [URL], encoding: String = "") {
        for url in urls where url.isFileURL {
            let path = url.standardizedFileURL.resolvingSymlinksInPath()
            if (try? path.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
                if editors.isEmpty { newDocument() }
                active?.showFolder(path)
            } else if let editor = editors.first(where: { $0.doc.url?.standardizedFileURL == path }) {
                editor.window?.makeKeyAndOrderFront(nil)
            } else {
                do {
                    let folder = active?.folder
                    let editor = add(Document(try Core.call("open", ["path": path.path, "encoding": encoding])))
                    if let folder { editor.showFolder(folder) }
                } catch {
                    guard encoding.isEmpty,
                        let meta = try? path.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
                        meta.isRegularFile == true, let size = meta.fileSize, size <= 8 * 1024 * 1024,
                        FileManager.default.isReadableFile(atPath: path.path)
                    else {
                        report(error)
                        continue
                    }
                    let alert = NSAlert()
                    alert.messageText = path.lastPathComponent
                    alert.informativeText = error.localizedDescription
                    let options = NSPopUpButton()
                    options.addItems(withTitles: Prefs.encodings + ["ISO-2022-JP"])
                    alert.accessoryView = options
                    alert.addButton(withTitle: L("文字コードを指定して開く", "Open with Encoding", "使用编码打开", "인코딩으로 열기"))
                    alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
                    if alert.runModal() == .alertFirstButtonReturn, let charset = options.titleOfSelectedItem {
                        open([path], encoding: charset)
                    }
                }
            }
        }
    }
}
