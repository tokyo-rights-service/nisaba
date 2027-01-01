import AppKit

final class DocumentTable: NSTableView {
    var accept: (() -> Void)?
    var nextPage: ((Bool) -> Void)?
    override func keyDown(with event: NSEvent) {
        if event.keyCode == 36 || event.keyCode == 76 { accept?() } else { super.keyDown(with: event) }
    }
    override func scrollWheel(with event: NSEvent) {
        super.scrollWheel(with: event)
        if event.scrollingDeltaY < 0 && visibleRect.maxY >= bounds.maxY - 10 { nextPage?(true) }
        if event.scrollingDeltaY > 0 && visibleRect.minY <= 10 { nextPage?(false) }
    }
}
@MainActor
final class Inspector: NSView, NSTableViewDataSource, NSTableViewDelegate, NSTextViewDelegate {
    private unowned let editor: Editor
    private var doc: Document { editor.doc }
    private let scroll = NSScrollView()
    let table = DocumentTable()
    let preview = NSTextView()
    private let info = NSTextField(labelWithString: "")
    private let previous = NSButton()
    private let next = NSButton()
    private var followingScroll = false
    private var revision = -1
    private var timer: Timer?
    private var rows = 0
    private var columns = 0
    private var first = 0
    private var header = 0
    private var base = 0
    private var issues = [Fields]()
    private var issueIndex = -1
    private var headings = [Fields]()
    private var cache = [Int: [[Any]]]()
    private var nodes = [[Any]]()
    private var visible = [Int]()
    private var folded = Set<Int>()
    private var lastFormat: Format?
    private let limit = 64

    init(_ owner: Editor) {
        editor = owner
        super.init(frame: .zero)
        for clip in [scroll.contentView, owner.scroll.contentView] {
            clip.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(
                self, selector: #selector(follow(_:)), name: NSView.boundsDidChangeNotification, object: clip)
        }
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        table.usesAlternatingRowBackgroundColors = true
        table.columnAutoresizingStyle = .noColumnAutoresizing
        table.allowsColumnReordering = false
        table.style = .fullWidth
        table.intercellSpacing = NSSize(width: 8, height: 3)
        table.rowHeight = 24
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.accept = { [weak self] in
            guard let self, self.doc.format.tree, self.visible.indices.contains(self.table.selectedRow),
                self.revision == self.doc.revision
            else { return }
            self.editNode(self.visible[self.table.selectedRow])
        }
        table.nextPage = { [weak self] forward in
            if let self, self.doc.format.table && self.doc.streamed { self.editor.scrollPage(forward) }
        }
        table.action = #selector(reveal)
        table.doubleAction = #selector(edit)
        preview.isEditable = false
        preview.isVerticallyResizable = true
        preview.autoresizingMask = [.width]
        preview.textContainerInset = NSSize(width: 20, height: 18)
        preview.textContainer?.widthTracksTextView = true
        preview.delegate = self
        preview.usesFindBar = true
        info.font = .systemFont(ofSize: 11)
        info.textColor = .secondaryLabelColor
        info.lineBreakMode = .byTruncatingTail
        for button in [previous, next] {
            button.image = NSImage(
                systemSymbolName: button === previous ? "chevron.left" : "chevron.right",
                accessibilityDescription: nil)
            button.isBordered = false
            button.target = self
            button.action = #selector(page(_:))
        }
        let bar = NSStackView(views: [info, NSView(), previous, next])
        bar.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12)
        for view in [scroll, bar] {
            addSubview(view)
            view.translatesAutoresizingMaskIntoConstraints = false
            view.leadingAnchor.constraint(equalTo: leadingAnchor).isActive = true
            view.trailingAnchor.constraint(equalTo: trailingAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: topAnchor),
            scroll.bottomAnchor.constraint(equalTo: bar.topAnchor),
            bar.heightAnchor.constraint(equalToConstant: 26),
            bar.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError() }

    @objc private func follow(_ notification: Notification) {
        guard !followingScroll, window != nil, doc.format == .markdown, editor.layout == 1,
            let source = notification.object as? NSClipView, let view = source.documentView
        else { return }
        let destination = source === scroll.contentView ? editor.scroll : scroll
        let target = destination.contentView
        guard let output = target.documentView else { return }
        let distance = view.frame.height - source.bounds.height
        let remaining = output.frame.height - target.bounds.height
        guard distance > 0, remaining > 0 else { return }
        let y = max(0, min(1, source.bounds.minY / distance)) * remaining
        guard abs(target.bounds.minY - y) > 1 else { return }
        followingScroll = true
        defer { followingScroll = false }
        target.scroll(to: NSPoint(x: target.bounds.minX, y: y))
        destination.reflectScrolledClipView(target)
    }

    func schedule() {
        timer?.invalidate()
        revision = -1
        timer = Timer.scheduledTimer(withTimeInterval: Double(Prefs.number("preview_ms")) / 1000, repeats: false) {
            [weak self] _ in
            MainActor.assumeIsolated { self?.refresh() }
        }
    }

    func refresh() {
        timer?.invalidate()
        guard !doc.closed, doc.format != .text, editor.layout != 0 else { return }
        followingScroll = true
        defer { followingScroll = false }
        let origin = scroll.contentView.bounds.origin
        if lastFormat != doc.format {
            first = 0
            lastFormat = doc.format
            folded.removeAll()
        }
        revision = -1
        rows = 0
        columns = 0
        cache.removeAll()
        table.tableColumns.forEach(table.removeTableColumn)
        previous.isHidden = true
        next.isHidden = true
        info.stringValue = ""
        do {
            if doc.format == .markdown {
                scroll.documentView = preview
                preview.frame.size = scroll.contentSize
                let data = try doc.call("markdown")
                preview.textStorage?.setAttributedString(render(data["blocks"] as? [Fields] ?? []))
                info.stringValue = "Markdown"
            } else {
                scroll.documentView = table
                if doc.format.table { try makeTable() } else { try makeTree() }
            }
            revision = doc.revision
        } catch { info.stringValue = error.localizedDescription }
        table.reloadData()
        scroll.contentView.scroll(to: origin)
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    private func column(_ title: String, width: CGFloat) {
        let item = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(String(table.numberOfColumns)))
        item.title = title
        item.width = width
        item.isEditable = false
        if let cell = item.dataCell as? NSTextFieldCell {
            cell.font = .systemFont(ofSize: 13)
            cell.lineBreakMode = .byTruncatingTail
        }
        table.addTableColumn(item)
    }

    private func cells(_ row: Int) -> [[Any]] {
        if let data = cache[row] { return data }
        let data =
            (try? doc.call("row", ["row": row, "column": first, "count": limit])["cells"] as? [[Any]]) ?? []
        if cache.count >= 512 { cache.removeAll(keepingCapacity: true) }
        cache[row] = data
        return data
    }

    private func makeTable() throws {
        let meta = try doc.call("table", ["flag": editor.simple])
        base = meta.int("base")
        columns = meta.int("columns")
        if first >= columns { first = 0 }
        header = min(meta.int("rows"), max(0, editor.header - base))
        rows = meta.int("rows") - header
        let labels = header > 0 ? cells(header - 1) : []
        column("#", width: 55)
        for i in 0..<min(limit, columns - first) {
            let name = labels.indices.contains(i) ? labels[i][0] as? String ?? "" : ""
            var n = i + first + 1
            var code = ""
            while n > 0 {
                n -= 1
                code = String(UnicodeScalar(65 + n % 26)!) + code
                n /= 26
            }
            column(name.isEmpty ? "\(i+first+1)(\(code))" : name, width: 145)
        }
        previous.isHidden = first == 0
        next.isHidden = first + limit >= columns
        info.stringValue = "\(rows) × \(columns)" + (meta.int("issue") > 0 ? "    ⚠︎ \(meta.int("issue"))" : "")
    }

    private func makeTree() throws {
        let data = try doc.call("json")
        issues = data["issues"] as? [Fields] ?? []
        nodes = data["nodes"] as? [[Any]] ?? []
        column(L("キー", "Key", "键", "키"), width: 245)
        column(L("値", "Value", "值", "값"), width: 320)
        info.stringValue = data["issue"] as? String ?? "\(nodes.count) " + L("項目", "items", "项", "항목")
        rebuildTree()
    }

    private func rebuildTree() {
        visible.removeAll()
        var hiddenBelow = Int.max
        for (index, node) in nodes.enumerated() {
            let depth = node[0] as! Int
            if depth > hiddenBelow { continue }
            visible.append(index)
            hiddenBelow = folded.contains(index) ? depth : Int.max
        }
        rows = visible.count
    }

    @objc private func page(_ sender: NSButton) {
        first = max(0, first + (sender === previous ? -limit : limit))
        refresh()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows }

    func tableView(_ tableView: NSTableView, objectValueFor tableColumn: NSTableColumn?, row: Int) -> Any? {
        guard revision == doc.revision, row >= 0, row < rows,
            let col = Int(tableColumn?.identifier.rawValue ?? "")
        else { return nil }
        if doc.format.table {
            if col == 0 { return "\(row+base+header+1)" }
            let values = cells(row + header)
            return values.indices.contains(col - 1) ? values[col - 1][0] : nil
        }
        let index = visible[row]
        let node = nodes[index]
        if col != 0 { return node[6] }
        let prefix = node[5] as! Bool ? "   " : (folded.contains(index) ? "▸ " : "▾ ")
        return String(repeating: "    ", count: min(60, node[0] as! Int)) + prefix
            + (node[1] as? String ?? node[2] as! String)
    }

    @objc private func reveal() {
        let row = table.clickedRow >= 0 ? table.clickedRow : table.selectedRow
        let col = table.clickedColumn - 1
        guard revision == doc.revision, row >= 0, row < rows else { return }
        if doc.format.table {
            let values = cells(row + header)
            if editor.recording && !editor.simple,
                let target = try? doc.call("recordAt", ["start": editor.selectionBytes.int("start")])
            {
                if col >= 0 && values.indices.contains(col) {
                    editor.steps.append([
                        "SelectCell": [
                            "delimiter": doc.separator, "rows": row + header - target.int("row"),
                            "column": col + first,
                        ] as Fields
                    ])
                }
            }
            if values.indices.contains(col) { editor.select(values[col][1] as! Int, values[col][2] as! Int) }
        } else {
            let node = nodes[visible[row]]
            editor.select(node[3] as! Int, node[4] as! Int)
        }
    }

    @objc private func edit() {
        let row = table.clickedRow >= 0 ? table.clickedRow : table.selectedRow
        let col = table.clickedColumn - 1
        guard revision == doc.revision, row >= 0, row < rows else { return }
        if doc.format.table {
            let values = cells(row + header)
            guard values.indices.contains(col),
                let value = prompt("\(row+base+header+1) × \(first+col+1)", values[col][0] as! String)
            else { return }
            let old = doc.revision
            editor.perform(
                "cell", ["row": row + header, "column": col + first, "text": value, "simple": editor.simple])
            if editor.recording && !editor.simple && old != doc.revision {
                editor.steps.append([
                    "Cell": ["delimiter": doc.separator, "rows": 0, "column": col + first, "value": value]
                        as Fields
                ])
            }
        } else {
            editNode(visible[row])
        }
    }
    private func editScalar(_ title: String, _ value: String) -> (String, Bool)? {
        let alert = NSAlert()
        alert.messageText = title
        let input = NSTextField(string: value)
        input.cell?.isScrollable = true
        input.widthAnchor.constraint(equalToConstant: 390).isActive = true
        let change = NSButton(
            checkboxWithTitle: L("JSON の型変更を許可", "Allow changing JSON type", "允许更改类型", "JSON 유형 변경 허용"),
            target: nil, action: nil)
        let box = NSStackView(views: [input, change])
        box.orientation = .vertical
        box.alignment = .leading
        box.frame.size = box.fittingSize
        alert.accessoryView = box
        alert.window.initialFirstResponder = input
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        return (input.stringValue, change.state == .on)
    }
    private func editNode(_ index: Int) {
        let node = nodes[index]
        if node[5] as! Bool {
            let range = doc.text.range(bytes: node[3] as! Int, node[4] as! Int)
            if let (value, changeType) = editScalar(
                node[2] as! String, (doc.text as NSString).substring(with: range))
            {
                editor.perform("value", ["row": index, "text": value, "flag": changeType])
            }
        } else {
            if !folded.insert(index).inserted { folded.remove(index) }
            rebuildTree()
            table.reloadData()
        }
    }

    func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
        if let value = link as? String, value.hasPrefix("task:"), let start = Int(value.dropFirst(5)),
            revision == doc.revision
        {
            editor.perform("task", ["start": start])
        }
        return true
    }

    private func render(_ blocks: [Fields]) -> NSAttributedString {
        let output = NSMutableAttributedString()
        let size = Prefs.font.pointSize
        for block in blocks {
            let kind = block.string("kind")
            let style = NSMutableParagraphStyle()
            style.paragraphSpacing = 9
            style.lineSpacing = 3
            style.headIndent = CGFloat(block.int("depth")) * 16
            style.firstLineHeadIndent = style.headIndent
            var attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: size),
                .foregroundColor: NSColor.labelColor, .paragraphStyle: style,
            ]
            var prefix = ""
            var text = block.string("text")
            switch kind {
            case "heading":
                attrs[.font] = NSFont.systemFont(
                    ofSize: size + CGFloat(max(2, 18 - block.int("level") * 3)), weight: .semibold)
                style.paragraphSpacingBefore = 10
            case "code", "table":
                attrs[.font] = Prefs.font
                attrs[.backgroundColor] = NSColor.quaternaryLabelColor
            case "quote":
                prefix = "▏ "
                attrs[.foregroundColor] = NSColor.secondaryLabelColor
            case "task": prefix = block.flag("done") ? "☑  " : "☐  "
            case "list": prefix = block.string("prefix") + " "
            case "rule": text = "───────────────────────"
            default: break
            }
            let lead = NSMutableAttributedString(string: prefix, attributes: attrs)
            if kind == "task" {
                lead.addAttribute(.link, value: "task:\(block.int("at"))", range: NSRange(location: 0, length: 1))
            }
            output.append(lead)
            let line = NSMutableAttributedString(string: text + "\n", attributes: attrs)
            for span in block["spans"] as? [[Any]] ?? [] {
                let range = text.range(bytes: span[0] as! Int, span[1] as! Int)
                switch span[2] as! String {
                case "Bold": line.applyFontTraits(.boldFontMask, range: range)
                case "Italic": line.applyFontTraits(.italicFontMask, range: range)
                case "Code": line.addAttribute(.font, value: Prefs.font, range: range)
                case "Strike": line.addAttribute(.strikethroughStyle, value: 1, range: range)
                case "Link": line.addAttribute(.foregroundColor, value: NSColor.linkColor, range: range)
                default: break
                }
            }
            output.append(line)
        }
        return output
    }
}

extension Inspector {
    func syncTree() {
        guard revision == doc.revision else { return }
        let at = editor.selectionBytes.int("start")
        if let row = visible.lastIndex(where: { idx in
            let node = nodes[idx]
            let from = node[7] as? Int ?? node[3] as! Int
            return from <= at && at <= (node[4] as! Int)
        }), row != table.selectedRow {
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            table.scrollRowToVisible(row)
        }
    }
    func highlightSelection() {
        guard doc.format.table,
            let position = try? doc.call("coordinates", ["start": editor.selectionBytes.int("start")])
        else { return }
        let col = position.int("column")
        if col < first || col >= first + limit {
            first = col / limit * limit
            refresh()
        }
        let row = position.int("row") - header
        guard row >= 0 && row < rows else { return }
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        table.scrollRowToVisible(row)
        table.scrollColumnToVisible(1 + col - first)
    }
    func jsonCommand(_ action: String) {
        if editor.layout == 0 { editor.setLayout(1) }
        if revision != doc.revision { refresh() }
        switch action {
        case "json.expand":
            folded.removeAll()
            rebuildTree()
            table.reloadData()
        case "json.issue", "json.nextIssue":
            guard !issues.isEmpty else {
                NSSound.beep()
                return
            }
            issueIndex = action == "json.issue" ? 0 : (issueIndex + 1) % issues.count
            let issue = issues[issueIndex]
            if editor.layout == 2 { editor.setLayout(1) }
            editor.select(issue.int("start"), issue.int("end"))
            info.stringValue = issue.string("message")
        default:
            let at = editor.selectionBytes.int("start")
            let selected =
                visible.indices.contains(table.selectedRow)
                ? visible[table.selectedRow] : nodes.lastIndex { ($0[3] as! Int) <= at && at <= ($0[4] as! Int) }
            guard let index = selected else {
                NSSound.beep()
                return
            }
            if action == "json.edit" { editNode(index) } else { copyText(nodes[index][2] as! String) }
        }
    }
    func outline() {
        guard let data = try? doc.call("markdown") else { return }
        headings = (data["blocks"] as? [Fields] ?? []).filter { $0.string("kind") == "heading" }
        let menu = NSMenu()
        for (i, h) in headings.enumerated() {
            let item = menu.addItem(withTitle: h.string("text"), action: #selector(jump(_:)), keyEquivalent: "")
            item.target = self
            item.tag = i
            item.indentationLevel = max(0, h.int("level") - 1)
        }
        if headings.isEmpty {
            NSSound.beep()
            return
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 16, y: editor.panes.bounds.maxY - 20), in: editor.panes)
    }
    @objc private func jump(_ sender: NSMenuItem) {
        let at = headings[sender.tag].int("start")
        if editor.layout == 2 { editor.setLayout(1) }
        editor.select(at, at)
    }
}
