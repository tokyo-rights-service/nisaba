import AppKit

@MainActor
func commandID(_ name: String) -> String {
    if name.hasPrefix("format.") { return "view." + name.dropFirst(7) }
    if name.hasPrefix("md.") { return "markdown." + name.dropFirst(3) }
    let names = [
        "document": "file.new", "window": "window.new", "new": "tab.new", "open": "file.open", "save": "file.save",
        "saveAs": "file.saveAs", "utf8": "file.utf8", "folder": "folder.add", "settings": "app.preferences",
        "close": "tab.close",
        "palette": "app.palette", "line": "edit.gotoLine", "sidebar": "view.sidebar", "pretty": "json.format",
        "compact": "json.minify",
        "record": "macro.record", "play": "macro.play", "pasteTable": "markdown.pasteTable",
        "invisibles": "view.marks", "lineNumbers": "view.margin",
        "nextTab": "tab.next", "prevTab": "tab.previous", "all": "edit.selectAll",
    ]
    if ["find", "next", "previous", "replace", "grep"].contains(name) { return "search." + name }
    if ["copy", "paste", "cut", "undo", "redo"].contains(name) { return "edit." + name }
    return names[name] ?? name
}

final class ShortcutsPanel: ToolPanel, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    typealias Bindings = [String: [String]]
    private var alternates = [NSMenuItem]()
    private var commands = [String: NSMenuItem]()
    private(set) var defaults = Bindings()
    private(set) var map = Bindings()
    private var filtered = [String]()
    private let table = NSTableView()
    private let field = NSTextField()
    private let filter = NSSearchField()
    private let special: [String: String] = {
        var keys = [
            "Tab": "\t", "Up": "\u{f700}", "Down": "\u{f701}", "Left": "\u{f702}", "Right": "\u{f703}",
            "Home": "\u{f729}", "End": "\u{f72b}",
        ]
        for i in 1...12 { keys["F\(i)"] = String(UnicodeScalar(0xf703 + i)!) }
        return keys
    }()
    init() {
        super.init(L("キーボードショートカット", "Keyboard Shortcuts", "键盘快捷键", "키보드 단축키"), width: 660, height: 465)
        filter.placeholderString = L("操作名・コマンドID・キーを検索", "Filter commands or keys", "搜索命令或快捷键", "명령 또는 키 검색")
        filter.delegate = self
        row(filter)
        table.dataSource = self
        table.delegate = self
        list(table)
        field.placeholderString = "Command+Shift+K"
        field.target = self
        field.action = #selector(assign)
        row(
            field, button(L("割り当て", "Assign", "分配", "지정"), #selector(assign)),
            button(L("解除", "Clear", "清除", "지우기"), #selector(clearKey)),
            button(L("既定に戻す", "Reset", "重置", "재설정"), #selector(reset)))
        row(
            button(L("読み込む…", "Import…", "导入…", "가져오기…"), #selector(importFile)),
            button(L("書き出す…", "Export…", "导出…", "내보내기…"), #selector(exportFile)),
            NSView(), button(L("すべて初期化…", "Reset All…", "全部重置…", "모두 재설정…"), #selector(resetAll)))
        row(note)
    }
    required init?(coder: NSCoder) { fatalError() }
    private func collect(_ menu: NSMenu) {
        for item in menu.items {
            if let submenu = item.submenu {
                collect(submenu)
                continue
            }
            guard let name = item.identifier?.rawValue,
                !["quit", "hide", "minimize", "zoom", "about", "merge", "detach"].contains(name)
            else { continue }
            let id = commandID(name)
            let mods = item.keyEquivalentModifierMask
            let key = item.keyEquivalent
            if mods.contains(.control) { continue }
            let prefix =
                (mods.contains(.command) ? "Ctrl+" : "") + (mods.contains(.option) ? "Alt+" : "")
                + (mods.contains(.shift) ? "Shift+" : "")
            let token = special.first { $0.value == key }?.key ?? key.uppercased()
            defaults[id] = key.isEmpty ? [] : [prefix + token]
            commands[id] = item
        }
    }
    func install(_ menu: NSMenu) {
        commands.removeAll()
        defaults.removeAll()
        collect(menu)
        let additional = [
            "edit.cursorUp": "Ctrl+Alt+Up", "edit.cursorDown": "Ctrl+Alt+Down", "edit.first": "Ctrl+Home",
            "edit.last": "Ctrl+End",
            "edit.selectFirst": "Ctrl+Shift+Home", "edit.selectLast": "Ctrl+Shift+End", "edit.redo": "Ctrl+Y",
            "view.splitRight": "Ctrl+Shift+J", "view.splitBelow": "Ctrl+Shift+K", "view.focusOther": "F8",
            "view.single": "Ctrl+Shift+U",
            "view.toolbar": "Ctrl+Shift+B", "tab.pin": "Ctrl+P", "search.next": "F3",
            "search.previous": "Shift+F3",
            "markdown.pasteTable": "Ctrl+Shift+V", "view.window": "Ctrl+Alt+N",
        ]
        for (id, key) in additional where commands[id] != nil { defaults[id, default: []].append(key) }
        map = defaults
        do { try change("load") } catch { message(error.localizedDescription) }
        reload()
    }
    private func apply() {
        for extra in alternates { extra.menu?.removeItem(extra) }
        alternates = []
        for (id, item) in commands {
            if let keys = map[id], let menu = item.menu {
                for key in keys.dropFirst() {
                    guard let extra = item.copy() as? NSMenuItem else { continue }
                    extra.isHidden = true
                    extra.allowsKeyEquivalentWhenHidden = true
                    setKey(key, on: extra)
                    menu.addItem(extra)
                    alternates.append(extra)
                }
            }
            setKey(map[id]?.first ?? "", on: item)
        }
        reload()
    }
    private func setKey(_ shortcut: String, on item: NSMenuItem) {
        guard let token = shortcut.split(separator: "+").last else {
            item.keyEquivalent = ""
            return
        }
        var flags = NSEvent.ModifierFlags()
        if shortcut.contains("Ctrl+") { flags.insert(.command) }
        if shortcut.contains("Alt+") { flags.insert(.option) }
        if shortcut.contains("Shift+") { flags.insert(.shift) }
        item.keyEquivalent = special[String(token)] ?? token.lowercased()
        item.keyEquivalentModifierMask = flags
    }
    func owner(_ key: String) -> String? { map.first { $0.value.contains(key) }?.key }
    @discardableResult func bundledKeys(_ data: Fields, applyChanges: Bool) throws -> Int {
        let encoded = String(decoding: try JSONSerialization.data(withJSONObject: data), as: UTF8.self)
        let result = try Core.call(
            "keys", ["data": defaults, "action": applyChanges ? "import" : "preview", "text": encoded])
        if applyChanges, let bindings = result["map"] as? Bindings {
            map = bindings
            apply()
        }
        return result.int("skipped")
    }
    func change(_ action: String, id: String = "", keys: [String] = [], path: String = "", reassign: Bool = false)
        throws
    {
        let result = try Core.call(
            "keys", ["data": defaults, "action": action, "name": id, "keys": keys, "path": path, "flag": reassign])
        if action == "preview" {
            let info = "\(result.int("skipped")) " + L("件を除外", "skipped", "跳过", "건 제외")
            if confirm(L("ショートカットを読み込みますか？", "Import these shortcuts?", "导入快捷键？", "단축키를 가져올까요?"), info) {
                try change("import", path: path)
            }
            return
        }
        if let new = result["map"] as? Bindings {
            map = new
            apply()
        }
        message(result.string("warning"))
    }
    private func perform(_ action: String, keys: [String] = [], path: String = "") {
        let id = selected ?? ""
        if ["reset", "assign"].contains(action) && id.isEmpty { return }
        let new = action == "reset" ? defaults[id] ?? [] : keys
        let conflicts = new.compactMap(owner).filter { $0 != id }
        if !conflicts.isEmpty
            && !confirm(
                L("キーを移動しますか？", "Reassign shortcut?", "重新分配？", "다시 지정할까요?"), conflicts.joined(separator: " · "))
        {
            return
        }
        do { try change(action, id: id, keys: keys, path: path, reassign: !conflicts.isEmpty) } catch {
            message(error.localizedDescription)
        }
    }
    func display(_ id: String) -> String {
        (map[id] ?? []).joined(separator: " / ").replacingOccurrences(of: "Ctrl+", with: "Command+")
            .replacingOccurrences(of: "Alt+", with: "Option+")
    }
    private var selected: String? {
        filtered.indices.contains(table.selectedRow) ? filtered[table.selectedRow] : nil
    }
    private func reload() {
        let old = selected
        filtered = commands.keys.sorted().filter { id in
            filter.stringValue.isEmpty
                || (commands[id]!.title + " " + id + " " + display(id)).localizedStandardContains(
                    filter.stringValue)
        }
        table.reloadData()
        if !filtered.isEmpty {
            table.selectRowIndexes(
                IndexSet(integer: filtered.firstIndex(of: old ?? "") ?? 0), byExtendingSelection: false)
        }
        tableViewSelectionDidChange(Notification(name: NSTableView.selectionDidChangeNotification))
    }
    func controlTextDidChange(_ obj: Notification) { reload() }
    func numberOfRows(in tableView: NSTableView) -> Int { filtered.count }
    func tableView(_ view: NSTableView, objectValueFor column: NSTableColumn?, row: Int) -> Any? {
        let id = filtered[row]
        return commands[id]!.title + "     " + display(id) + "     ·     " + id
    }
    func tableViewSelectionDidChange(_ notification: Notification) {
        field.stringValue = selected.map(display) ?? ""
    }
    @objc private func assign() {
        let keys = field.stringValue.split(separator: "/").map { value -> String in
            let parts = value.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: "⌘", with: "Ctrl+")
                .replacingOccurrences(of: "⌥", with: "Alt+").replacingOccurrences(of: "⇧", with: "Shift+").split(
                    separator: "+")
            return parts.map { part in
                switch part.lowercased() {
                case "cmd", "command", "ctrl": return "Ctrl"
                case "alt", "option": return "Alt"
                case "shift": return "Shift"
                default:
                    return part.count == 1 || part.lowercased().hasPrefix("f")
                        ? part.uppercased() : part.capitalized
                }
            }.joined(separator: "+")
        }
        perform("assign", keys: keys)
    }
    @objc private func clearKey() { perform("assign") }
    @objc private func reset() { perform("reset") }
    @objc private func resetAll() {
        if confirm(L("すべて初期化しますか？", "Reset all shortcuts?", "全部重置？", "모두 재설정할까요?")) { perform("resetAll") }
    }
    @objc private func importFile() {
        let panel = NSOpenPanel()
        if panel.runModal() == .OK, let url = panel.url { perform("preview", path: url.path) }
    }
    @objc private func exportFile() {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "shortcuts.json"
        if panel.runModal() == .OK, let url = panel.url { perform("export", path: url.path) }
    }
}
