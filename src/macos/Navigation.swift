import AppKit

extension Editor: NSSplitViewDelegate {
    func splitView(
        _ splitView: NSSplitView, effectiveRect proposedEffectiveRect: NSRect,
        forDrawnRect drawnRect: NSRect, ofDividerAt dividerIndex: Int
    ) -> NSRect {
        proposedEffectiveRect.union(drawnRect.insetBy(dx: -5, dy: 0))
    }

    func splitViewDidResizeSubviews(_ notification: Notification) {
        App.current.changed()
    }
}

private final class Entry: NSObject {
    let url: URL
    let folder: Bool
    init(_ file: URL) {
        url = file
        let meta = try? file.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
        folder = meta?.isDirectory == true && meta?.isSymbolicLink != true
    }
    lazy var children: [Entry] = {
        guard folder else { return [] }
        let files = try? FileManager.default.contentsOfDirectory(
            at: url,
            includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey], options: [.skipsHiddenFiles])
        return (files ?? []).map(Entry.init).sorted {
            if $0.folder != $1.folder { return $0.folder }
            return $0.url.lastPathComponent.localizedStandardCompare($1.url.lastPathComponent) == .orderedAscending
        }
    }()
}

final class Sidebar: NSScrollView, NSOutlineViewDataSource, NSOutlineViewDelegate, NSSearchFieldDelegate {
    private let list = NSOutlineView()
    private let filter = NSSearchField()
    private func children(_ parent: Entry) -> [Entry] {
        if filter.stringValue.isEmpty { return parent.children }
        return parent.children.filter {
            $0.folder || $0.url.lastPathComponent.localizedStandardContains(filter.stringValue)
        }
    }
    func controlTextDidChange(_ notification: Notification) { list.reloadData() }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard selector == #selector(NSResponder.cancelOperation(_:)) else { return false }
        filter.stringValue = ""
        list.reloadData()
        window?.makeFirstResponder((window?.windowController as? Editor)?.source)
        return true
    }
    private var roots = [Entry]()
    private var favorites = Set<URL>()
    private var targetURL: URL?
    var locations: [String] { roots.map { $0.url.path } }
    var marked: [String] { favorites.map(\.path) }
    func restore(_ folders: [String], marked: [String]) {
        favorites = Set(marked.map { URL(fileURLWithPath: $0) })
        for path in folders { load(URL(fileURLWithPath: path)) }
    }
    init() {
        super.init(frame: NSRect(x: 0, y: 0, width: 225, height: 480))
        let column = NSTableColumn(identifier: .init("files"))
        list.addTableColumn(column)
        list.outlineTableColumn = column
        let header = NSTableHeaderView(frame: NSRect(x: 0, y: 0, width: 225, height: 34))
        filter.placeholderString = L("ファイル名で絞り込む", "Filter files", "筛选文件", "파일 필터")
        filter.delegate = self
        header.addSubview(filter)
        filter.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            filter.leadingAnchor.constraint(equalTo: header.leadingAnchor, constant: 7),
            filter.trailingAnchor.constraint(equalTo: header.trailingAnchor, constant: -7),
            filter.centerYAnchor.constraint(equalTo: header.centerYAnchor),
        ])
        list.headerView = header
        // The name column follows the sidebar, including after the outline is reloaded.
        list.autoresizingMask = [.width]
        column.resizingMask = .autoresizingMask
        // Leave room for source-list insets and a non-overlay scrollbar at minimum width.
        column.minWidth = 100
        widthAnchor.constraint(greaterThanOrEqualToConstant: 160).isActive = true
        list.style = .sourceList
        list.rowHeight = 26
        list.dataSource = self
        list.delegate = self
        list.target = self
        list.doubleAction = #selector(openEntry)
        let menu = NSMenu()
        menu.delegate = self
        list.menu = menu
        documentView = list
        hasVerticalScroller = true
        list.sizeLastColumnToFit()
        drawsBackground = false
    }
    required init?(coder: NSCoder) { fatalError() }

    func load(_ url: URL) {
        if !roots.contains(where: { $0.url == url }) { roots.append(Entry(url)) }
        list.reloadData()
        roots.forEach { list.expandItem($0) }
    }
    @objc private func openEntry() {
        guard let entry = list.item(atRow: list.clickedRow) as? Entry else { return }
        if entry.folder {
            if list.isItemExpanded(entry) { list.collapseItem(entry) } else { list.expandItem(entry) }
        } else {
            App.current.open([entry.url])
        }
    }
    func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        (item as? Entry).map { children($0).count } ?? roots.count
    }
    func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
        if let item = item as? Entry { return children(item)[index] }
        return roots[index]
    }
    func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
        (item as? Entry)?.folder ?? false
    }
    func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
        guard let entry = item as? Entry else { return nil }
        let icon = NSImageView(
            image: NSImage(
                systemSymbolName: favorites.contains(entry.url) ? "star.fill" : entry.folder ? "folder" : "doc",
                accessibilityDescription: nil)!)
        icon.contentTintColor = entry.folder ? .controlAccentColor : .secondaryLabelColor
        let label = NSTextField(labelWithString: entry.url.lastPathComponent)
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        label.lineBreakMode = .byTruncatingMiddle
        label.font = .systemFont(ofSize: 13)
        let row = NSStackView(views: [icon, label])
        row.translatesAutoresizingMaskIntoConstraints = true
        row.autoresizingMask = [.width]
        row.toolTip = entry.url.path
        return row
    }
}

final class LineNumbers: NSRulerView {
    var base = 0
    override init(scrollView: NSScrollView?, orientation: NSRulerView.Orientation) {
        super.init(scrollView: scrollView, orientation: orientation)
        clientView = scrollView?.documentView
        ruleThickness = 64
    }
    required init(coder: NSCoder) { fatalError() }

    override func drawHashMarksAndLabels(in rect: NSRect) {
        guard let view = clientView as? NSTextView, let manager = view.layoutManager,
            let container = view.textContainer
        else { return }
        let string = view.string as NSString
        let origin = view.textContainerOrigin
        let bounds = view.visibleRect.offsetBy(dx: -origin.x, dy: -origin.y)
        let glyphs = manager.glyphRange(forBoundingRect: bounds, in: container)
        let start = manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil).location
        let font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        let attributes: [NSAttributedString.Key: Any] = [
            .font: font, .foregroundColor: NSColor.tertiaryLabelColor,
        ]
        var line = 1
        var offset = 0
        while offset < start {
            offset = NSMaxRange(string.lineRange(for: NSRange(location: offset, length: 0)))
            line += 1
        }
        let from = line
        let mode = Prefs.string("margin")
        let counts =
            mode == "number"
            ? nil
            : (try? (view.delegate as? Editor)?.doc.call(
                "metrics",
                [
                    "row": line - 1, "column": max(40, Int(bounds.height / 8) + 8),
                    "count": Prefs.number("tab_width"),
                ]))?["counts"] as? [[Any]]
        func draw(_ y: CGFloat) {
            var label = "\(line+base)"
            if let counts, counts.indices.contains(line - from) {
                let count = counts[line - from][mode == "bytes" ? 1 : 0]
                label += "  " + ((count as? Int).map { String($0) } ?? "–")
            }
            let text = label as NSString
            let point = convert(NSPoint(x: 0, y: y + origin.y), from: view)
            text.draw(
                at: NSPoint(x: ruleThickness - 9 - text.size(withAttributes: attributes).width, y: point.y + 2),
                withAttributes: attributes)
        }
        while offset < string.length {
            let glyph = manager.glyphIndexForCharacter(at: offset)
            if glyph >= NSMaxRange(glyphs) { break }
            draw(manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY)
            offset = NSMaxRange(string.lineRange(for: NSRange(location: offset, length: 0)))
            line += 1
        }
        if manager.extraLineFragmentTextContainer != nil { draw(manager.extraLineFragmentRect.minY) }
    }
}

extension Sidebar: NSMenuDelegate {
    func refresh() {
        roots = roots.map { Entry($0.url) }.sorted { favorites.contains($0.url) && !favorites.contains($1.url) }
        list.reloadData()
        for root in roots { list.expandItem(root) }
        App.current.changed()
    }
    func reveal(_ url: URL) {
        filter.stringValue = ""
        list.reloadData()
        guard let parent = roots.first(where: { $0.url.path == url.deletingLastPathComponent().path }) else {
            return
        }
        list.expandItem(parent)
        if let child = parent.children.first(where: { $0.url.path == url.path }) {
            let row = list.row(forItem: child)
            if row >= 0 {
                list.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
                list.scrollRowToVisible(row)
            }
        }
    }
    func menuNeedsUpdate(_ menu: NSMenu) {
        if menu === list.menu {
            targetURL = (list.item(atRow: list.clickedRow) as? Entry)?.url ?? roots.first?.url
        }
        menu.removeAllItems()
        guard let url = targetURL else { return }
        let folder =
            url.hasDirectoryPath || (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
        func add(_ action: String, _ title: String) {
            let item = menu.addItem(withTitle: title, action: #selector(chooseAction(_:)), keyEquivalent: "")
            item.target = self
            item.identifier = .init(action)
        }
        add("new", L("新規ファイル…", "New File…", "新建文件…", "새 파일…"))
        add("folder", L("新規フォルダ…", "New Folder…", "新建文件夹…", "새 폴더…"))
        if !folder { add("copy", L("複製…", "Duplicate…", "复制…", "복제…")) }
        add("rename", L("名前を変更…", "Rename…", "重命名…", "이름 변경…"))
        menu.addItem(.separator())
        add("path", CommandNames.title("file.copyPath"))
        add("browse", L("Finderで表示", "Reveal in Finder", "在访达中显示", "Finder에서 보기"))
        add("favorite", L("お気に入りを切り替え", "Toggle Favorite", "切换收藏", "즐겨찾기 전환"))
        if roots.contains(where: { $0.url == url }) {
            add("remove", L("サイドバーから削除", "Remove from Sidebar", "从侧边栏移除", "사이드바에서 제거"))
        }
        menu.addItem(.separator())
        add("trash", L("ゴミ箱に入れる…", "Move to Trash…", "移到废纸篓…", "휴지통으로 이동…"))
    }
    func actions(_ url: URL?) {
        guard let url else {
            App.current.choose(folder: true)
            return
        }
        targetURL = url
        let menu = NSMenu()
        menu.delegate = self
        menuNeedsUpdate(menu)
        menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }
    @objc private func chooseAction(_ item: NSMenuItem) {
        guard var url = targetURL, let action = item.identifier?.rawValue else { return }
        switch action {
        case "browse":
            NSWorkspace.shared.activateFileViewerSelecting([url])
            return
        case "path":
            copyText(url.path)
            return
        case "favorite":
            if !favorites.insert(url).inserted { favorites.remove(url) }
            refresh()
            return
        case "remove":
            roots.removeAll { $0.url == url }
            if let active = App.current.active, active.sidebar === self { active.showFolder(roots.first?.url) }
            refresh()
            return
        default: break
        }
        var dir = (try? url.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
        if !dir && ["new", "folder"].contains(action) {
            url = url.deletingLastPathComponent()
            dir = true
        }
        do {
            _ = try Core.call("inspect", ["path": url.path, "flag": dir])
            var name = ""
            if action == "trash" {
                guard confirm(item.title, url.path) else { return }
            } else {
                guard
                    let entered = prompt(
                        item.title, ["rename", "copy"].contains(action) ? url.lastPathComponent : "")
                else { return }
                name = entered
            }
            let result = try Core.call(
                "filesystem", ["action": action, "name": name, "path": url.path, "flag": dir])
            for e in App.current.editors {
                if action == "rename" {
                    try e.doc.call("read")
                    e.update()
                    let old = url.path
                    e.sidebar.roots = e.sidebar.roots.map { entry in
                        let path = entry.url.path
                        if path == old || path.hasPrefix(old + "/") {
                            return Entry(
                                URL(fileURLWithPath: result.string("path") + String(path.dropFirst(old.count))))
                        }
                        return entry
                    }
                    if e.folder == url { e.showFolder(URL(fileURLWithPath: result.string("path"))) }
                }
                if e.folder != nil { e.sidebar.refresh() }
            }
            if action == "new" { App.current.open([URL(fileURLWithPath: result.string("path"))]) }
        } catch { App.current.report(error) }
    }
}
