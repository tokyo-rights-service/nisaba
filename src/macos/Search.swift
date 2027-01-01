import AppKit

@MainActor
func confirm(_ title: String, _ detail: String = "", accept: String = "OK") -> Bool {
    let dialog = NSAlert()
    dialog.messageText = title
    dialog.informativeText = detail
    dialog.addButton(withTitle: accept)
    dialog.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
    return dialog.runModal() == .alertFirstButtonReturn
}

@MainActor
class ToolPanel: NSWindowController, NSWindowDelegate {
    let stack = NSStackView()
    let note = NSTextField(labelWithString: "")
    init(_ title: String, width: CGFloat = 590, height: CGFloat = 400) {
        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.titled, .closable, .resizable, .utilityWindow], backing: .buffered, defer: false)
        super.init(window: panel)
        panel.isReleasedWhenClosed = false
        panel.title = title
        panel.delegate = self
        panel.isFloatingPanel = true
        panel.minSize = NSSize(width: width, height: height)
        panel.center()
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.edgeInsets = NSEdgeInsets(top: 16, left: 16, bottom: 16, right: 16)
        stack.spacing = 10
        panel.contentView = stack
        note.textColor = .secondaryLabelColor
        note.lineBreakMode = .byTruncatingTail
        note.font = .systemFont(ofSize: 12)
    }
    required init?(coder: NSCoder) { fatalError() }
    @discardableResult func row(_ views: NSView...) -> NSStackView {
        let line = NSStackView(views: views)
        line.detachesHiddenViews = true
        line.setHuggingPriority(.defaultLow, for: .horizontal)
        stack.addArrangedSubview(line)
        line.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32).isActive = true
        return line
    }
    func button(_ name: String, _ selector: Selector) -> NSButton {
        NSButton(title: name, target: self, action: selector)
    }
    func list(_ table: NSTableView) {
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder
        table.style = .inset
        table.rowHeight = 23
        table.headerView = nil
        let col = NSTableColumn(identifier: .init("item"))
        col.resizingMask = .autoresizingMask
        table.addTableColumn(col)
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.target = self
        stack.addArrangedSubview(scroll)
        scroll.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -32).isActive = true
        scroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 90).isActive = true
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
    }
    func message(_ text: String) {
        note.stringValue = text
        note.toolTip = text
    }
    func windowWillClose(_ notification: Notification) {}
    override func cancelOperation(_ sender: Any?) { close() }
}

final class SearchPanel: ToolPanel, NSTableViewDataSource {
    let pattern = NSComboBox()
    let substitution = NSComboBox()
    let scope = NSPopUpButton()
    let directory = NSTextField()
    let mask = NSTextField()
    let recursive = NSButton(
        checkboxWithTitle: L("サブフォルダ", "Subfolders", "子文件夹", "하위 폴더"), target: nil, action: nil)
    let column = NSTextField(string: "1")
    private var flags = [String: NSButton]()
    private var timer: Timer?
    private var scopes = ["document", "selection", "column", "tabs", "folder"]
    private(set) var hits = [Fields]()
    private let results = NSTableView()
    private let replaceOne = NSButton()
    private let replaceAll = NSButton()
    private var folderLine: NSStackView!
    private var replaceLine: NSStackView!
    private weak var hostEditor: Editor?
    private var query: Fields = [:]
    private var selection: NSRange?
    private var originalRevision = 0
    private var direction = 1
    private var partial = false
    private var canEdit: Bool { scope.indexOfSelectedItem < 3 && !replaceLine.isHidden }
    private var kind: String { scopes[scope.indexOfSelectedItem] }
    private var options: Fields { flags.mapValues { $0.state == .on } }

    init() {
        super.init(L("検索と置換", "Find and Replace", "查找和替换", "찾기 및 바꾸기"), width: 670, height: 496)
        scope.addItems(withTitles: [
            L("書類", "Document", "文档", "문서"), L("選択範囲", "Selection", "选区", "선택 영역"),
            L("列", "Column", "列", "열"), L("全タブ", "All Tabs", "所有标签页", "모든 탭"), L("フォルダ", "Folder", "文件夹", "폴더"),
        ])
        scope.target = self
        scope.action = #selector(setScope)
        column.widthAnchor.constraint(equalToConstant: 55).isActive = true
        column.setAccessibilityLabel(L("列番号", "Column number", "列号", "열 번호"))
        row(
            scope, column, NSView(),
            button(L("履歴を消去", "Clear History", "清除历史", "기록 지우기"), #selector(clearHistory)),
            button(L("停止", "Stop", "停止", "중지"), #selector(stop)))
        mask.placeholderString = "*.txt;*.md"
        mask.widthAnchor.constraint(equalToConstant: 128).isActive = true
        directory.placeholderString = L("検索するフォルダ", "Folder", "文件夹", "폴더")
        folderLine = row(directory, button("…", #selector(choose)), mask, recursive)
        recursive.state = Prefs.bool("recursive") ? .on : .off
        pattern.placeholderString = L("検索する文字列", "Find", "查找", "찾기")
        substitution.placeholderString = L("置換後の文字列", "Replace with", "替换为", "바꿀 내용")
        pattern.target = self
        pattern.action = #selector(search)
        row(
            pattern, button(L("検索", "Find", "查找", "찾기"), #selector(search)), button("↑", #selector(previous)),
            button("↓", #selector(next)))
        replaceOne.title = L("置換", "Replace", "替换", "바꾸기")
        replaceAll.title = L("すべて置換", "Replace All", "全部替换", "모두 바꾸기")
        for button in [replaceOne, replaceAll] {
            button.target = self
            button.action = #selector(replace(_:))
            button.bezelStyle = .rounded
        }
        replaceLine = row(substitution, replaceOne, replaceAll)
        func check(_ id: String, _ title: String) -> NSButton {
            let button = NSButton(checkboxWithTitle: title, target: self, action: #selector(option(_:)))
            flags[id] = button
            if Prefs.bool(id) { button.state = .on }
            return button
        }
        row(
            check("case", L("大文字・小文字を区別", "Match case", "区分大小写", "대소문자 구분")),
            check("word", L("単語単位", "Whole words", "全字匹配", "단어 단위")),
            check("regex", L("正規表現", "Regex", "正则表达式", "정규식")), check("escapes", "\\n  \\t"), NSView())
        row(
            check("width", L("全角・半角を同一視", "Fold width", "忽略宽度", "너비 무시")),
            check("kana", L("ひらがな・カタカナを同一視", "Fold kana", "忽略假名差异", "가나 무시")),
            check("compose", L("正規化", "Normalize", "规范化", "정규화")), NSView())
        results.dataSource = self
        results.action = #selector(showMatch)
        list(results)
        row(note)
        setScope()
    }
    required init?(coder: NSCoder) { fatalError() }
    func applySettings(_ key: String) {
        for id in ["case", "word"] where key == id || key == "language" {
            flags[id]?.state = Prefs.bool(id) ? .on : .off
        }
        if key == "recursive" || key == "language" { recursive.state = Prefs.bool("recursive") ? .on : .off }
        if !Prefs.bool("history") { clearHistory() }
    }
    func present(_ e: Editor, _ id: String) {
        stop()
        hostEditor = e
        scope.selectItem(at: id == "grep" ? 4 : 0)
        directory.stringValue =
            e.folder?.path ?? e.doc.url?.deletingLastPathComponent().path ?? directory.stringValue
        setScope()
        let range = e.current.selectedRange()
        if range.length > 0 && range.length < 512 {
            pattern.stringValue = (e.current.string as NSString).substring(with: range)
        }
        showWindow(nil)
        window?.makeFirstResponder(pattern)
        pattern.selectText(nil)
        if id == "grep" && directory.stringValue.isEmpty { choose() }
    }
    @objc func setScope() {
        folderLine.isHidden = kind != "folder"
        column.isHidden = kind != "column"
        replaceLine.isHidden = kind == "folder" || kind == "tabs"
        selection = nil
        stop()
        hits = []
        results.reloadData()
        replaceOne.isEnabled = false
        replaceAll.isEnabled = false
    }
    @objc private func option(_ sender: NSButton) {
        if sender.state == .on {
            if sender === flags["regex"] {
                for key in ["width", "kana", "compose"] { flags[key]?.state = .off }
            } else if ["width", "kana", "compose"].contains(where: { flags[$0] === sender }) {
                flags["regex"]?.state = .off
            }
        }
    }
    @objc private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        if panel.runModal() == .OK, let url = panel.url { directory.stringValue = url.path }
    }
    @objc private func clearHistory() {
        pattern.removeAllItems()
        substitution.removeAllItems()
    }
    private func remember(_ field: NSComboBox) {
        let value = field.stringValue
        guard Prefs.bool("history"), !value.isEmpty else { return }
        if field.indexOfItem(withObjectValue: value) != NSNotFound { field.removeItem(withObjectValue: value) }
        field.insertItem(withObjectValue: value, at: 0)
        if field.numberOfItems > 24 { field.removeItem(at: 24) }
    }
    override func windowWillClose(_ notification: Notification) { stop() }
    @objc func stop() {
        if timer != nil { _ = try? Core.call("stop", ["action": "search"]) }
        timer?.invalidate()
        timer = nil
    }
    @objc func search() { start(1) }
    func start(_ step: Int) {
        stop()
        guard let e = hostEditor, !e.doc.closed, e.commit() else { return }
        if kind == "folder" && directory.stringValue.isEmpty {
            choose()
            if directory.stringValue.isEmpty { return }
        }
        if kind == "column" && (!e.doc.format.table || e.doc.streamed) {
            message(
                L("通常サイズのCSV・TSVを選択してください", "Select a standard CSV or TSV", "请选择普通 CSV 或 TSV", "일반 CSV/TSV를 선택하세요")
            )
            return
        }
        if kind == "selection" && (selection == nil || originalRevision != e.doc.revision) {
            selection = e.current.selectedRange()
        }
        let range = selection ?? e.current.selectedRange()
        originalRevision = e.doc.revision
        direction = step
        remember(pattern)
        remember(substitution)
        hits = []
        results.reloadData()
        replaceAll.isEnabled = false
        replaceOne.isEnabled = false
        message(L("検索中…", "Searching…", "正在搜索…", "검색 중…"))
        var seen = Set<Int>()
        let ids = App.current.editors.map { $0.doc.id }.filter { seen.insert($0).inserted }
        query = [
            "action": kind, "text": pattern.stringValue, "column": max(0, column.integerValue), "simple": e.simple,
            "options": options, "path": directory.stringValue, "flag": recursive.state == .on,
            "name": mask.stringValue, "ids": ids,
            "start": e.doc.text.byteOffset(range.location), "end": e.doc.text.byteOffset(NSMaxRange(range)),
        ]
        if canEdit { query["data"] = substitution.stringValue }
        do {
            try e.doc.call("search", query)
            timer = Timer.scheduledTimer(
                timeInterval: 0.05, target: self, selector: #selector(poll), userInfo: nil, repeats: true)
        } catch { message(error.localizedDescription) }
    }
    @objc func poll() {
        do {
            let data = try Core.call("results")
            if data.flag("pending") { return }
            timer?.invalidate()
            timer = nil
            hits = data["rows"] as? [Fields] ?? []
            results.reloadData()
            partial = data.flag("partial")
            message("\(hits.count)  " + data.string("detail"))
            replaceOne.isEnabled = canEdit && !hits.isEmpty
            replaceAll.isEnabled = replaceOne.isEnabled && !partial
            if !hits.isEmpty && kind != "folder" && kind != "tabs" {
                let at = (hostEditor?.doc.state.int("start") ?? 0) + query.int(direction > 0 ? "end" : "start")
                let index =
                    direction > 0
                    ? hits.firstIndex { $0.int("start") >= at } : hits.lastIndex { $0.int("end") <= at }
                chooseHit(index ?? (direction > 0 ? 0 : hits.count - 1))
            }
        } catch {
            stop()
            message(error.localizedDescription)
        }
    }
    private var fresh: Bool {
        query.string("text") == pattern.stringValue && query.string("action") == kind
            && query.string("data") == substitution.stringValue
            && (query["options"] as? NSDictionary)?.isEqual(to: options) == true
            && query.int("column") == column.integerValue
            && hostEditor?.doc.revision == originalRevision && hostEditor?.simple == query.flag("simple")
    }
    func move(_ step: Int, in e: Editor) {
        if hostEditor !== e || !fresh || hits.isEmpty {
            hostEditor = e
            start(step)
            return
        }
        direction = step
        chooseHit((results.selectedRow + step + hits.count) % hits.count)
    }
    @objc private func previous() { if let hostEditor { move(-1, in: hostEditor) } }
    @objc private func next() { if let hostEditor { move(1, in: hostEditor) } }
    private func chooseHit(_ index: Int) {
        results.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        results.scrollRowToVisible(index)
        showMatch()
    }
    private func record(_ e: Editor, replacing: Bool, all: Bool = false) {
        guard e.recording, kind == "document" || (kind == "column" && !e.simple) else { return }
        var spec: Fields = ["pattern": pattern.stringValue, "options": options]
        if kind == "column" { spec["column"] = [e.doc.separator, column.integerValue - 1] as [Any] }
        if replacing {
            e.steps.append(["Replace": ["query": spec, "value": substitution.stringValue, "all": all] as Fields])
        } else {
            e.steps.append(["Find": ["query": spec, "forward": direction > 0] as Fields])
        }
    }
    @objc private func showMatch() {
        guard hits.indices.contains(results.selectedRow) else { return }
        do {
            let result = try Core.call("result", ["row": results.selectedRow])
            let target: Editor
            if let file = result["file"] as? Fields {
                target = App.current.add(Document(file))
            } else if let hostEditor, !hostEditor.doc.closed, hostEditor.doc.id == result.int("id") {
                target = hostEditor
            } else if let e = App.current.editors.first(where: { $0.doc.id == result.int("id") }) {
                target = e
            } else {
                return
            }
            if target.layout == 2 { target.setLayout(1) }
            target.perform("position", ["start": result.int("start"), "end": result.int("end")])
            target.window?.orderFront(nil)
            if target === hostEditor { record(target, replacing: false) }
        } catch { message(error.localizedDescription) }
    }
    func replaceCurrent() { replace(replaceOne) }
    @objc private func replace(_ sender: NSButton) {
        guard let e = hostEditor, !e.doc.closed, e.commit(), !hits.isEmpty else { return }
        guard fresh else {
            search()
            return
        }
        let all = sender === replaceAll
        if all {
            guard !partial,
                confirm("\(hits.count) " + L("件を置換しますか？", "matches. Replace all?", "处，全部替换？", "개를 바꾸시겠습니까?"))
            else { return }
        } else {
            guard hits.indices.contains(results.selectedRow) else { return }
            let hit = hits[results.selectedRow]
            let offset = e.doc.state.int("start")
            guard
                e.current.selectedRange()
                    == e.doc.text.range(bytes: hit.int("start") - offset, hit.int("end") - offset)
            else {
                showMatch()
                return
            }
        }
        let old = e.doc.revision
        e.perform("replaceMatches", ["row": max(0, results.selectedRow), "flag": all])
        if old != e.doc.revision { record(e, replacing: true, all: all) }
        setScope()
    }
    func numberOfRows(in tableView: NSTableView) -> Int { hits.count }
    func tableView(_ tableView: NSTableView, objectValueFor column: NSTableColumn?, row: Int) -> Any? {
        hits[row].string("title")
    }
}
