import AppKit

/// The palette uses the same titles, enabled state and actions as the main menu.
@MainActor
final class Palette: NSObject, NSSearchFieldDelegate, NSTableViewDataSource {
    private let search = NSSearchField()
    private let table = NSTableView()
    private var commands = [(String, String)]()
    private var matches = [(String, String)]()

    private func collect(_ menu: NSMenu) {
        for item in menu.items where !item.isHidden {
            if let submenu = item.submenu {
                collect(submenu)
            } else if let id = item.identifier?.rawValue, id != "palette",
                (item.target === App.current && App.current.validateMenuItem(item))
                    || CommandNames.names[commandID(id)] != nil && item.target == nil
            {
                let keys = App.current.shortcuts.display(commandID(id))
                commands.append((menu.title + "  ›  " + item.title + "    " + keys, id))
            }
        }
    }

    func choose() -> String? {
        guard let menu = NSApp.mainMenu else { return nil }
        collect(menu)
        let alert = NSAlert()
        alert.messageText = L("コマンドを検索", "Search Commands", "搜索命令", "명령 검색")
        let accessory = NSView(frame: NSRect(x: 0, y: 0, width: 410, height: 298))
        search.frame = NSRect(x: 0, y: 266, width: 410, height: 28)
        search.delegate = self
        accessory.addSubview(search)
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 410, height: 256))
        let column = NSTableColumn(identifier: .init("command"))
        column.width = 400
        table.addTableColumn(column)
        table.headerView = nil
        table.style = .inset
        table.rowHeight = 24
        table.dataSource = self
        table.target = self
        table.doubleAction = #selector(accept)
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        accessory.addSubview(scroll)
        alert.accessoryView = accessory
        alert.window.initialFirstResponder = search
        alert.addButton(withTitle: L("実行", "Run", "执行", "실행"))
        alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
        filter()
        guard alert.runModal() == .alertFirstButtonReturn, matches.indices.contains(table.selectedRow) else {
            return nil
        }
        let id = matches[table.selectedRow].1
        return id
    }
    @objc private func accept() { NSApp.stopModal(withCode: .alertFirstButtonReturn) }
    func numberOfRows(in tableView: NSTableView) -> Int { matches.count }
    func tableView(_ tableView: NSTableView, objectValueFor column: NSTableColumn?, row: Int) -> Any? {
        matches[row].0
    }
    private func filter() {
        let query = search.stringValue
        matches = commands.filter {
            query.isEmpty || $0.0.localizedStandardContains(query)
                || commandID($0.1).localizedStandardContains(query)
                || CommandNames.names[commandID($0.1)]?.joined(separator: " ").localizedStandardContains(query)
                    == true
        }
        table.reloadData()
        if !matches.isEmpty { select(0) }
    }
    private func select(_ index: Int) {
        guard matches.indices.contains(index) else { return }
        table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        table.scrollRowToVisible(index)
    }
    func controlTextDidChange(_ obj: Notification) { filter() }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.moveUp(_:)): select(table.selectedRow - 1)
        case #selector(NSResponder.moveDown(_:)): select(table.selectedRow + 1)
        case #selector(NSResponder.insertNewline(_:)): accept()
        default: return false
        }
        return true
    }
}
