import AppKit

final class DocumentWindow: NSWindow {
    override func newWindowForTab(_ sender: Any?) { App.current.newDocument() }
}

final class Source: NSTextView {
    // TextKit coalesces zero-length entries in selectedRanges. Keep our own
    // insertion points and leave the first with the input method.
    private var rectangle: [[Int]]?
    private var additional = [NSValue]()
    var inputRanges: [NSValue] {
        get { additional.isEmpty ? selectedRanges : additional }
        set {
            rectangle = nil
            additional = []
            guard let first = newValue.first else { return }
            if newValue.count > 1 && newValue.contains(where: { $0.rangeValue.length == 0 }) {
                setSelectedRange(first.rangeValue)
                additional = newValue
            } else {
                selectedRanges = newValue
            }
            needsDisplay = true
        }
    }
    func clearExtra() {
        rectangle = nil
        if !additional.isEmpty {
            additional = []
            needsDisplay = true
        }
    }
    override func draw(_ rect: NSRect) {
        super.draw(rect)
        drawMarks(in: rect)
        guard let manager = layoutManager, let container = textContainer else { return }
        let length = string.utf16.count
        for value in additional.dropFirst() {
            let range = value.rangeValue
            if NSMaxRange(range) > length { continue }
            if range.length > 0 {
                let glyphs = manager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
                NSColor.selectedTextBackgroundColor.withAlphaComponent(0.5).setFill()
                manager.boundingRect(forGlyphRange: glyphs, in: container).offsetBy(
                    dx: textContainerOrigin.x, dy: textContainerOrigin.y
                ).fill()
            } else {
                let line = firstRect(forCharacterRange: range, actualRange: nil)
                if let window {
                    var local = convert(window.convertFromScreen(line), from: nil)
                    local.size.width = 1.5
                    insertionPointColor.setFill()
                    local.fill()
                }
            }
        }
    }
    private var host: Editor? { delegate as? Editor }
    private func multi(_ action: String, _ text: String = "") -> Bool {
        guard inputRanges.count > 1 || rectangle != nil, !hasMarkedText(), let e = host, !e.recording else {
            return false
        }
        guard isEditable || action == "copy" else { return true }
        let ranges =
            rectangle
            ?? inputRanges.map {
                [e.doc.text.byteOffset($0.rangeValue.location), e.doc.text.byteOffset(NSMaxRange($0.rangeValue))]
            }
        var input: Fields = [
            "count": Prefs.number("tab_width"), "action": action, "data": ranges, "text": text,
            "name": e.doc.newline,
        ]
        do {
            var result = try e.doc.call("multi", input)
            if result.flag("confirm") {
                guard
                    confirm(
                        L(
                            "すべての選択範囲に同じ内容を貼り付けますか？", "Paste the same clipboard into every selection?", "粘贴到全部选区？",
                            "각 선택 영역에 붙여넣을까요?"))
                else { return true }
                input["flag"] = true
                result = try e.doc.call("multi", input)
            }
            if action == "copy" {
                copyText(result.string("text"))
                return true
            }
            e.applyResponse(result)
            if let carets = result["carets"] as? [Int], !carets.isEmpty {
                inputRanges = carets.map { NSValue(range: e.doc.text.range(bytes: $0, $0)) }
            }
        } catch { App.current.report(error) }
        return true
    }
    func selectRectangle(_ range: NSRange, left: Int, right: Int) {
        guard let e = host else { return }
        do {
            let data = try e.doc.call(
                "rectangle",
                [
                    "start": string.byteOffset(range.location), "end": string.byteOffset(NSMaxRange(range)),
                    "column": left, "row": right, "count": Prefs.number("tab_width"),
                ])
            guard let spans = data["ranges"] as? [[Int]] else { return }
            inputRanges = spans.map { NSValue(range: string.range(bytes: $0[0], $0[1])) }
            rectangle = spans
        } catch { App.current.report(error) }
    }
    override func mouseDown(with event: NSEvent) {
        let block = event.modifierFlags.contains(.option)
        guard block || event.modifierFlags.contains(.command), let e = host, !e.recording, !hasMarkedText(),
            let window
        else {
            clearExtra()
            super.mouseDown(with: event)
            return
        }
        window.makeFirstResponder(self)
        let origin = convert(event.locationInWindow, from: nil)
        let anchor = characterIndexForInsertion(at: origin)
        let prior = inputRanges.map { $0.rangeValue }
        let unit = (" " as NSString).size(withAttributes: [.font: Prefs.font]).width
        func column(_ x: CGFloat) -> Int {
            max(0, Int(((x - textContainerOrigin.x - (textContainer?.lineFragmentPadding ?? 0)) / unit).rounded()))
        }
        while let next = window.nextEvent(matching: [.leftMouseDragged, .leftMouseUp]) {
            autoscroll(with: next)
            let point = convert(next.locationInWindow, from: nil)
            let head = characterIndexForInsertion(at: point)
            let range = NSRange(location: min(anchor, head), length: abs(head - anchor))
            if block {
                let text = string as NSString
                var start = 0
                var end = 0
                text.getLineStart(&start, end: nil, contentsEnd: &end, for: range)
                if range.length > 0 {
                    text.getLineStart(
                        nil, end: nil, contentsEnd: &end, for: NSRange(location: NSMaxRange(range), length: 0))
                }
                selectRectangle(
                    NSRange(location: start, length: end - start), left: column(origin.x), right: column(point.x))
            } else {
                let rest = prior.filter { NSMaxRange($0) < range.location || $0.location > NSMaxRange(range) }
                inputRanges = (rest + [range]).sorted { $0.location < $1.location }.map { NSValue(range: $0) }
            }
            if next.type == .leftMouseUp { break }
        }
    }
    override func insertText(_ string: Any, replacementRange: NSRange) {
        if replacementRange.location == NSNotFound, let value = string as? String, multi("insert", value) {
            return
        }
        super.insertText(string, replacementRange: replacementRange)
    }
    override func paste(_ sender: Any?) {
        if let value = NSPasteboard.general.string(forType: .string), multi("paste", value) { return }
        super.paste(sender)
    }
    override func copy(_ sender: Any?) { if !multi("copy") { super.copy(sender) } }
    override func cut(_ sender: Any?) {
        if isEditable && multi("copy") { _ = multi("insert") } else { super.cut(sender) }
    }
    override func deleteBackward(_ sender: Any?) { if !multi("back") { super.deleteBackward(sender) } }
    override func deleteForward(_ sender: Any?) { if !multi("forward") { super.deleteForward(sender) } }
    override func cancelOperation(_ sender: Any?) {
        if inputRanges.count > 1 || rectangle != nil {
            clearExtra()
            setSelectedRange(selectedRange())
        } else if host?.playback != nil {
            host?.stopPlayback()
        } else {
            super.cancelOperation(sender)
        }
    }
    override func scrollWheel(with event: NSEvent) {
        super.scrollWheel(with: event)
        guard let e = host, e.doc.streamed, !hasMarkedText(), inputRanges.count == 1, selectedRange().length == 0
        else { return }
        if event.scrollingDeltaY < 0 && visibleRect.maxY >= bounds.maxY - 24 { e.scrollPage(true) }
        if event.scrollingDeltaY > 0 && visibleRect.minY <= 24 { e.scrollPage(false) }
    }
    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        let col = Prefs.number("guide")
        if col > 0 {
            let x =
                textContainerOrigin.x + (textContainer?.lineFragmentPadding ?? 0) + CGFloat(col)
                * (" " as NSString).size(withAttributes: [.font: Prefs.font]).width
            NSColor.separatorColor.setFill()
            NSRect(x: x, y: rect.minY, width: 1, height: rect.height).fill()
        }
    }
    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { (delegate as? Editor)?.focused = self }
        return ok
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let urls = sender.draggingPasteboard.readObjects(
            forClasses: [NSURL.self],
            options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty
        {
            App.current.open(urls)
            return true
        }
        return super.performDragOperation(sender)
    }
}

@MainActor
func prompt(_ title: String, _ initial: String = "") -> String? {
    let alert = NSAlert()
    alert.messageText = title
    let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 360, height: 26))
    field.stringValue = initial
    field.cell?.isScrollable = true
    alert.accessoryView = field
    alert.window.initialFirstResponder = field
    alert.addButton(withTitle: "OK")
    alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
    return alert.runModal() == .alertFirstButtonReturn ? field.stringValue : nil
}

@MainActor
final class Editor: NSWindowController, NSWindowDelegate, NSTextViewDelegate {
    let doc: Document
    let source = Source(frame: NSRect(x: 0, y: 0, width: 600, height: 400))
    let scroll = NSScrollView()
    private(set) var second: Source?
    private let secondaryScroll = NSScrollView()
    fileprivate weak var focused: Source?
    var current: Source { focused ?? source }
    var comparison: Editor?
    weak var parentEditor: Editor?
    private var structured: Bool { doc.format != .text && layout != 0 }
    let panes = NSSplitView()
    let comparisonSplit = NSSplitView()
    let outer = NSSplitView()
    let status = NSTextField(labelWithString: "")
    let detail = NSTextField(labelWithString: "")
    let modeButton = NSPopUpButton()
    var switcher: NSToolbarItemGroup?
    lazy var inspector = Inspector(self)
    lazy var sidebar = Sidebar()
    private(set) var folder: URL?
    private(set) var layout = 0
    private var editing = false
    private var hint: NSRange?
    private var loading: Timer?
    private var measurement: Timer?
    private var scrolled = Date.distantPast
    var pinned = false
    var header = 0
    var simple = false
    var manualPreview = false
    var inlinePreview = false
    var playback: Timer?
    var deleteDirection: Bool?
    var recording = false
    var steps = [Any]()
    var snapshot: Fields {
        let range = current.selectedRange()
        return [
            "id": doc.id, "mode": doc.format.rawValue, "layout": layout,
            "roots": sidebar.locations, "favorites": sidebar.marked,
            "inline": inlinePreview, "manual": manualPreview, "sidebarWidth": Int(sidebar.frame.width),
            "compareVertical": comparisonSplit.isVertical, "compare": comparison?.doc.id ?? 0,
            "comparePage": comparison?.doc.state.int("start") ?? 0,
            "compareOffset": comparison?.source.selectedRange().location ?? 0,
            "scrollY": Int(scroll.contentView.bounds.minY), "scrollX": Int(scroll.contentView.bounds.minX),
            "pinned": pinned, "simple": simple, "header": header, "vertical": panes.isVertical,
            "frame": window?.frameDescriptor ?? "", "page": doc.state.int("start"),
            "offset": range.location, "length": range.length, "folder": folder?.path ?? "",
        ]
    }

    init(_ document: Document, view: Fields) {
        doc = document
        let win = DocumentWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1040, height: 700),
            styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        super.init(window: win)
        win.isReleasedWhenClosed = false
        win.tabbingIdentifier = "nisaba"
        win.tabbingMode = .automatic
        win.minSize = NSSize(width: 650, height: 380)
        win.center()
        if Prefs.bool("window") && !view.string("frame").isEmpty { win.setFrame(from: view.string("frame")) }
        pinned = view.flag("pinned")
        inlinePreview = view.flag("inline")
        manualPreview = view.flag("manual")
        simple = view.flag("simple")
        header = view["header"] as? Int ?? (Prefs.bool("header") ? 1 : 0)
        win.delegate = self
        win.toolbarStyle = .unified
        if let format = Format(rawValue: view.string("mode")), !doc.streamed || format.table || format == .text {
            doc.format = format
        }
        if doc.streamed && view["page"] != nil {
            _ = try? doc.call("page", ["action": "restore", "start": view.int("page")])
        }
        source.string = doc.text
        setup(source, in: scroll)
        for split in [outer, panes, comparisonSplit] {
            split.isVertical = true
            split.dividerStyle = .thin
        }
        panes.isVertical = view["vertical"] as? Bool ?? true
        panes.addArrangedSubview(scroll)
        comparisonSplit.isVertical = view["compareVertical"] as? Bool ?? true
        comparisonSplit.addArrangedSubview(panes)
        outer.delegate = self
        outer.addArrangedSubview(comparisonSplit)
        let bar = NSStackView()
        bar.spacing = 12
        bar.edgeInsets = NSEdgeInsets(top: 3, left: 12, bottom: 3, right: 12)
        for label in [status, detail] {
            label.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
            label.textColor = .secondaryLabelColor
            label.lineBreakMode = .byTruncatingTail
        }
        bar.addArrangedSubview(status)
        bar.addArrangedSubview(NSView())
        if doc.streamed {
            for (action, symbol) in [
                ("first", "backward.end"), ("previous", "chevron.left"),
                ("next", "chevron.right"), ("last", "forward.end"),
            ] {
                let button = NSButton(
                    image: NSImage(systemSymbolName: symbol, accessibilityDescription: action)!,
                    target: self, action: #selector(page(_:)))
                button.identifier = NSUserInterfaceItemIdentifier(action)
                button.isBordered = false
                bar.addArrangedSubview(button)
            }
        }
        bar.addArrangedSubview(detail)
        modeButton.isBordered = false
        modeButton.controlSize = .small
        modeButton.target = self
        modeButton.action = #selector(selectFormat)
        bar.addArrangedSubview(modeButton)
        let rule = NSBox()
        rule.boxType = .separator
        let content = win.contentView!
        for component in [outer, rule, bar] {
            content.addSubview(component)
            component.translatesAutoresizingMaskIntoConstraints = false
            component.leadingAnchor.constraint(equalTo: content.leadingAnchor).isActive = true
            component.trailingAnchor.constraint(equalTo: content.trailingAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            comparisonSplit.widthAnchor.constraint(greaterThanOrEqualToConstant: 320),
            outer.topAnchor.constraint(equalTo: content.topAnchor),
            outer.bottomAnchor.constraint(equalTo: rule.topAnchor),
            rule.bottomAnchor.constraint(equalTo: bar.topAnchor),
            bar.heightAnchor.constraint(equalToConstant: 28),
            bar.bottomAnchor.constraint(equalTo: content.bottomAnchor),
        ])
        content.layoutSubtreeIfNeeded()
        layout = view["layout"] as? Int ?? (doc.format == .text ? 0 : 1)
        configure()
        let offset = max(0, min(view.int("offset"), doc.text.utf16.count))
        source.setSelectedRange(
            NSRange(location: offset, length: max(0, min(view.int("length"), doc.text.utf16.count - offset))))
        source.scrollRangeToVisible(source.selectedRange())
        if view["scrollY"] != nil {
            let clip = scroll.contentView
            var bounds = clip.bounds
            bounds.origin = NSPoint(x: view.int("scrollX"), y: view.int("scrollY"))
            clip.scroll(to: clip.constrainBoundsRect(bounds).origin)
            scroll.reflectScrolledClipView(clip)
        }
        sidebar.restore(view["roots"] as? [String] ?? [], marked: view["favorites"] as? [String] ?? [])
        if !view.string("folder").isEmpty { showFolder(URL(fileURLWithPath: view.string("folder"))) }
        if folder != nil && view.int("sidebarWidth") > 0 {
            outer.setPosition(CGFloat(view.int("sidebarWidth")), ofDividerAt: 0)
        }
        if !doc.state.flag("complete") && view.isEmpty {
            loading = Timer.scheduledTimer(
                timeInterval: 0.04, target: self, selector: #selector(loadChunk), userInfo: nil, repeats: true)
        }
    }
    required init?(coder: NSCoder) { fatalError() }

    private func setup(_ source: Source, in scroll: NSScrollView) {
        source.isRichText = false
        // TextKit's paragraph controls would overlay our own column ruler.
        source.usesRuler = false
        source.importsGraphics = false
        source.usesFindBar = true
        source.allowsUndo = false
        source.isAutomaticQuoteSubstitutionEnabled = false
        source.isAutomaticDashSubstitutionEnabled = false
        source.isAutomaticTextReplacementEnabled = false
        source.isAutomaticSpellingCorrectionEnabled = false
        source.isAutomaticLinkDetectionEnabled = false
        source.isAutomaticDataDetectionEnabled = false
        source.isVerticallyResizable = true
        source.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        source.textContainerInset = NSSize(width: 14, height: 14)
        source.registerForDraggedTypes([.fileURL])
        source.delegate = self
        scroll.hasVerticalScroller = true
        scroll.documentView = source
        scroll.horizontalRulerView = ColumnRuler(scrollView: scroll, orientation: .horizontalRuler)
        scroll.verticalRulerView = LineNumbers(scrollView: scroll, orientation: .verticalRuler)
        scroll.hasVerticalRuler = true
    }

    private func configure(_ source: Source, in scroll: NSScrollView) {
        let font = Prefs.font
        let style = NSMutableParagraphStyle()
        style.tabStops = []
        style.defaultTabInterval =
            CGFloat(Prefs.number("tab_width")) * (" " as NSString).size(withAttributes: [.font: font]).width
        source.defaultParagraphStyle = style
        source.font = font
        source.textColor = .textColor
        source.typingAttributes = [.font: font, .foregroundColor: NSColor.textColor, .paragraphStyle: style]
        source.textStorage?.addAttribute(
            .paragraphStyle, value: style, range: NSRange(location: 0, length: source.string.utf16.count))
        source.backgroundColor = Prefs.bool("neutral") ? .textBackgroundColor : .controlBackgroundColor
        source.isContinuousSpellCheckingEnabled = Prefs.bool("spell")
        scroll.hasVerticalRuler = Prefs.bool("lineNumbers")
        scroll.hasHorizontalRuler = Prefs.bool("ruler")
        scroll.rulersVisible = Prefs.bool("lineNumbers") || Prefs.bool("ruler")
        source.needsDisplay = true
        let wrap = Prefs.bool("wrap")
        scroll.hasHorizontalScroller = !wrap
        source.isHorizontallyResizable = !wrap
        source.autoresizingMask = [.width]
        source.setFrameSize(
            NSSize(width: scroll.contentSize.width, height: max(scroll.contentSize.height, source.frame.height)))
        source.textContainer?.containerSize = NSSize(
            width: wrap ? scroll.contentSize.width : CGFloat.greatestFiniteMagnitude,
            height: CGFloat.greatestFiniteMagnitude)
        source.textContainer?.widthTracksTextView = wrap
        source.sizeToFit()
    }

    func configure() {
        configure(source, in: scroll)
        if let second { configure(second, in: secondaryScroll) }
        modeButton.removeAllItems()
        modeButton.addItems(withTitles: Format.allCases.map(\.title))
        modeButton.autoenablesItems = false
        if doc.streamed {
            for (i, f) in Format.allCases.enumerated() {
                modeButton.item(at: i)?.isEnabled = f.table || f == .text
            }
        }
        installToolbar()
        if let comparison {
            comparison.configure(comparison.source, in: comparison.scroll)
        }
        setLayout(layout)
        update()
    }

    func showFolder(_ url: URL?) {
        folder = url
        if let url {
            sidebar.load(url)
            if sidebar.superview == nil {
                let width = sidebar.frame.width
                outer.insertArrangedSubview(sidebar, at: 0)
                // Prefer resizing the editor with the window, but let divider drags win.
                outer.setHoldingPriority(.init(251), forSubviewAt: 0)
                outer.adjustSubviews()
                outer.setPosition(width, ofDividerAt: 0)
            }
        } else {
            sidebar.removeFromSuperview()
        }
        App.current.changed()
    }

    @objc private func selectFormat() { setFormat(Format.allCases[modeButton.indexOfSelectedItem]) }
    func setFormat(_ format: Format) {
        guard !doc.streamed || format.table || format == .text else { return }
        doc.format = format
        installToolbar()
        setLayout(format == .text ? 0 : max(layout, 1))
    }

    private init(paneOf owner: Editor, document: Document, page: Int) {
        doc = Document(viewOf: document)
        super.init(window: nil)
        parentEditor = owner
        if doc.streamed { _ = try? doc.call("page", ["action": "restore", "start": page]) }
        source.string = doc.text
        setup(source, in: scroll)
        configure(source, in: scroll)
        update()
    }
    var focusedEditor: Editor {
        if let comparison, window?.firstResponder === comparison.source { return comparison }
        return self
    }
    func compare(_ other: Document, page: Int) {
        guard commit(), comparison?.commit() != false else { return }
        removeComparison()
        let pane = Editor(paneOf: self, document: other, page: page)
        comparison = pane
        comparisonSplit.addArrangedSubview(pane.scroll)
        comparisonSplit.adjustSubviews()
        comparisonSplit.setPosition(
            (comparisonSplit.isVertical ? comparisonSplit.bounds.width : comparisonSplit.bounds.height) / 2,
            ofDividerAt: 0)
        App.current.changed()
    }
    func chooseComparison() {
        let items = App.current.editors
        let alert = NSAlert()
        alert.messageText = L("並べて表示", "Show Side by Side", "并排显示", "나란히 보기")
        let picker = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 300, height: 26))
        for (i, item) in items.enumerated() { picker.addItem(withTitle: "\(i+1)  " + (item.window?.title ?? "")) }
        picker.selectItem(at: items.firstIndex { $0 !== self } ?? 0)
        alert.accessoryView = picker
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
        if alert.runModal() == .alertFirstButtonReturn, items.indices.contains(picker.indexOfSelectedItem) {
            let other = items[picker.indexOfSelectedItem].doc
            compare(other, page: other.state.int("start"))
        }
    }
    func removeComparison() {
        if let comparison {
            window?.makeFirstResponder(source)
            comparison.scroll.removeFromSuperview()
            comparison.disposeView()
            self.comparison = nil
            App.current.changed()
        }
    }
    func setLayout(_ value: Int) {
        layout = max(0, min(value, doc.format == .text ? 1 : 2))
        if doc.format != .text || layout == 0 {
            if focused === second { focused = source }
            secondaryScroll.removeFromSuperview()
        }
        modeButton.selectItem(withTitle: doc.format.title)
        switcher?.selectedIndex = layout
        if layout == 2 {
            scroll.removeFromSuperview()
        } else if scroll.superview == nil {
            panes.insertArrangedSubview(scroll, at: 0)
        }
        if !structured {
            inspector.removeFromSuperview()
            if layout == 1 {
                if second == nil {
                    let view = Source(frame: source.frame)
                    setup(view, in: secondaryScroll)
                    view.layoutManager?.replaceTextStorage(source.textStorage!)
                    configure(view, in: secondaryScroll)
                    second = view
                }
                if secondaryScroll.superview == nil { panes.addArrangedSubview(secondaryScroll) }
            }
        } else {
            if inspector.superview == nil { panes.addArrangedSubview(inspector) }
            inspector.refresh()
        }
        panes.adjustSubviews()
        if layout == 1 {
            panes.setPosition((panes.isVertical ? panes.bounds.width : panes.bounds.height) / 2, ofDividerAt: 0)
        }
        if layout != 2 { window?.makeFirstResponder(current) }
        App.current.changed()
    }

    func update() {
        let untitled = L("名称未設定", "Untitled", "未命名", "무제")
        window?.title = doc.url?.lastPathComponent ?? (doc.id > 1 ? "\(untitled) \(doc.id)" : untitled)
        if pinned { window?.title = "● " + (window?.title ?? "") }
        window?.representedURL = doc.url
        window?.isDocumentEdited = doc.dirty
        window?.toolbar?.validateVisibleItems()
        let state = doc.state
        var size = ByteCountFormatter.string(fromByteCount: Int64(state.int("bytes")), countStyle: .file)
        if let progress = state["stream"] as? [Int], progress.count == 2 {
            size = "\(state.int("start"))–\(state.int("end")) / \(progress[1])"
        }
        let encoding = state.string("encoding") + (state.flag("bom") ? " BOM" : "")
        let line = doc.newline == "\r\n" ? "CRLF" : (doc.newline == "\r" ? "CR" : "LF")
        detail.stringValue = "\(size)    \(encoding)    \(line)"
        scroll.verticalRulerView?.needsDisplay = true
        secondaryScroll.verticalRulerView?.needsDisplay = true
        updateStatus()
    }

    func updateStatus() {
        let count = current.selectedRange().length
        let lines = L("行", "lines", "行", "줄")
        status.stringValue =
            (recording ? "● REC   " : "") + "\(doc.state.int("lines")) \(lines)"
            + (count > 0 ? "    \(count) UTF-16" : "")
        measurement?.invalidate()
        if !doc.closed && !current.hasMarkedText() {
            measurement = Timer.scheduledTimer(
                timeInterval: 0.10, target: self, selector: #selector(measure), userInfo: nil, repeats: false)
        }
        if doc.streamed && !doc.state.flag("complete") && !isLoading { status.stringValue += "   ⏸" }
    }

    @objc func measure() {
        guard !doc.closed, !current.hasMarkedText(), playback == nil else { return }
        var args = selectionBytes
        args["count"] = Prefs.number("tab_width")
        guard let data = try? doc.call("metrics", args) else { return }
        let column = Prefs.string("rulerMode") == "byte" ? data.int("byteColumn") : data.int("column")
        let bytes = (data["encoded"] as? Int).map { "\($0) B" } ?? L("変換不可", "Cannot encode", "无法编码", "인코딩 불가")
        let chars = Prefs.bool("character") ? "    \(data.int("chars")) " + L("文字", "chars", "字符", "글자") : ""
        status.stringValue =
            (recording ? "● REC   " : "") + "\(data.int("line")):\(column)   /   \(doc.state.int("lines")) "
            + L("行", "lines", "行", "줄") + chars + "    " + bytes
        if !doc.state.flag("complete") && !isLoading { status.stringValue += "    ⏸" }
        for scroller in [scroll, secondaryScroll] {
            scroller.horizontalRulerView?.needsDisplay = true
            if let ruler = scroller.verticalRulerView as? LineNumbers {
                ruler.base = data.int("base")
                ruler.needsDisplay = true
            }
        }
        updateInline()
        if structured && doc.format.tree && window?.firstResponder === current { inspector.syncTree() }
    }
    func scrollPage(_ forward: Bool) {
        let at = doc.state.int("start")
        let end = doc.state.int("end")
        guard forward ? end < doc.state.int("bytes") : at > 0, Date().timeIntervalSince(scrolled) > 0.35 else {
            return
        }
        scrolled = Date()
        perform("page", ["action": forward ? "scrollNext" : "scrollPrev"])
        let position = (forward ? end : at) - doc.state.int("start")
        select(position, position)
        current.centerSelectionInVisibleArea(nil)
    }

    func textDidBeginEditing(_ notification: Notification) {
        focused = notification.object as? Source
    }

    func textViewDidChangeSelection(_ notification: Notification) {
        updateStatus()
        App.current.changed()
    }

    func textView(
        _ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange,
        replacementString: String?
    ) -> Bool {
        focused = textView as? Source
        hint = textView.hasMarkedText() ? nil : affectedCharRange
        return true
    }

    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.cancelOperation(_:)), playback != nil {
            stopPlayback()
            return true
        }
        if current.inputRanges.count > 1 && NSStringFromSelector(selector).hasPrefix("move") {
            current.clearExtra()
        }
        recordCommand(selector)
        if selector == #selector(NSResponder.insertNewline(_:)), doc.format == .markdown, !recording,
            !textView.hasMarkedText()
        {
            if let result = try? doc.call(
                "markup",
                [
                    "action": "enter", "start": selectionBytes.int("start"), "end": selectionBytes.int("end"),
                    "flag": doc.newline == "\r\n",
                ])
            {
                applyResponse(result)
                return true
            }
        }
        if selector == #selector(NSResponder.insertNewline(_:)), doc.newline != "\n" {
            textView.insertText(doc.newline, replacementRange: textView.selectedRange())
            return true
        }
        return false
    }

    func textDidChange(_ notification: Notification) {
        if !editing && !current.hasMarkedText() { _ = commit() }
    }

    @discardableResult
    func commit() -> Bool {
        if current.hasMarkedText() { current.unmarkText() }
        defer {
            hint = nil
            deleteDirection = nil
        }
        do {
            if let (start, end, value) = try doc.commit(current.string, hint: hint) {
                if recording {
                    if start < end {
                        if value.isEmpty && deleteDirection != nil {
                            steps.append(["Delete": ["backward": deleteDirection ?? true]])
                        } else {
                            steps.append("DeleteSelection")
                        }
                    }
                    if !value.isEmpty { steps.append(["Text": value]) }
                }
                update()
                if structured && !(manualPreview && doc.format == .markdown) { inspector.schedule() }
                synchronize()
                App.current.changed()
            }
            return true
        } catch {
            replaceSource()
            App.current.report(error)
            return false
        }
    }

    func synchronize() {
        for e in App.current.views where e !== self && e.doc.id == doc.id && !e.doc.closed {
            if e.doc.revision == doc.revision && e.doc.dirty == doc.dirty && e.doc.url == doc.url
                && e.doc.state.int("bytes") == doc.state.int("bytes")
                && e.doc.state.flag("complete") == doc.state.flag("complete")
            {
                continue
            }
            do { try e.doc.call("sync") } catch {
                App.current.report(error)
                continue
            }
            let location = min(e.current.selectedRange().location, e.doc.text.utf16.count)
            e.replaceSource()
            e.current.setSelectedRange(NSRange(location: location, length: 0))
            e.update()
            if e.structured { e.inspector.refresh() }
        }
    }
    private func replaceSource() {
        editing = true
        defer { editing = false }
        source.clearExtra()
        second?.clearExtra()
        source.string = doc.text
        source.typingAttributes = [
            .font: Prefs.font, .foregroundColor: NSColor.textColor,
            .paragraphStyle: source.defaultParagraphStyle ?? NSParagraphStyle.default,
        ]
        hint = nil
    }

    func select(_ start: Int, _ end: Int) {
        current.clearExtra()
        let range = doc.text.range(bytes: start, end)
        current.setSelectedRange(range)
        current.scrollRangeToVisible(range)
    }

    func perform(_ op: String, _ arguments: Fields = [:]) {
        guard commit() else { return }
        let range = current.selectedRange()
        var fields: Fields = [
            "start": doc.text.byteOffset(range.location), "end": doc.text.byteOffset(NSMaxRange(range)),
        ]
        fields.merge(arguments) { _, v in v }
        do {
            let result = try doc.call(op, fields)
            applyResponse(result)
        } catch { App.current.report(error) }
    }

    func applyResponse(_ result: Fields) {
        if !source.string.utf8.elementsEqual(doc.text.utf8) { replaceSource() }
        let cursor = result.int("cursor")
        select(cursor, result["selection"] as? Int ?? cursor)
        update()
        if structured { inspector.refresh() }
        synchronize()
        App.current.changed()
        if let message = result["message"] as? String { status.stringValue = message }
    }

    var isLoading: Bool { loading?.isValid == true }
    func toggleLoading() {
        if let master = App.current.editors.first(where: { $0.doc.id == doc.id && $0.isLoading }) {
            master.loading?.invalidate()
        } else if !doc.state.flag("complete") {
            loading = Timer.scheduledTimer(
                timeInterval: 0.04, target: self, selector: #selector(loadChunk), userInfo: nil, repeats: true)
        }
        update()
    }
    @objc private func loadChunk() {
        do {
            try doc.call("load")
            if doc.state.int("start") == 0 && doc.state.int("end") < 524280 && !current.hasMarkedText() {
                let range = current.selectedRange()
                try doc.call("page", ["action": "first"])
                replaceSource()
                current.setSelectedRange(range)
                if structured { inspector.refresh() }
                synchronize()
            }
            update()
            if doc.state.flag("complete") { loading?.invalidate() }
            synchronize()
        } catch {
            loading?.invalidate()
            App.current.report(error)
        }
    }

    @objc private func page(_ sender: NSButton) {
        let action = sender.identifier!.rawValue
        if action == "next" && doc.state.int("end") >= doc.state.int("bytes") { return }
        perform("page", ["action": action])
    }

    @discardableResult
    func save(as copy: Bool = false, utf8: Bool = false) -> Bool {
        guard commit() else { return false }
        var path = ""
        if copy || doc.url == nil {
            let panel = NSSavePanel()
            panel.directoryURL = doc.url?.deletingLastPathComponent() ?? folder
            panel.nameFieldStringValue =
                doc.url?.lastPathComponent ?? window!.title + "."
                + (doc.format == .text ? "txt" : doc.format.rawValue)
            guard panel.runModal() == .OK, let url = panel.url else { return false }
            if url != doc.url || utf8 { path = url.path }
        }
        do {
            try doc.call("save", ["path": path, "encoding": utf8 ? "UTF-8" : ""])
            update()
            synchronize()
            _ = try? doc.call("notify")
            App.current.changed()
            return true
        } catch {
            App.current.report(error)
            return false
        }
    }

    func confirmClose() -> Bool {
        guard commit() else { return false }
        if !steps.isEmpty
            && !confirm(L("未保存のマクロ記録を破棄しますか？", "Discard unsaved recording?", "放弃未保存的录制？", "미저장 기록을 버릴까요?"))
        {
            return false
        }
        guard doc.dirty else { return true }
        window?.makeKeyAndOrderFront(nil)
        let alert = NSAlert()
        alert.messageText = L(
            "「\(window!.title)」の変更を保存しますか？", "Save changes to \(window!.title)?",
            "保存 \(window!.title) 的更改？", "\(window!.title) 변경 사항을 저장하시겠습니까?")
        alert.addButton(withTitle: L("保存", "Save", "保存", "저장"))
        alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
        alert.addButton(withTitle: L("保存しない", "Don’t Save", "不保存", "저장 안 함"))
        switch alert.runModal() {
        case .alertFirstButtonReturn: return save()
        case .alertThirdButtonReturn: return true
        default: return false
        }
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if pinned && !confirm(L("固定タブを閉じますか？", "Close pinned tab?", "关闭固定标签页？", "고정 탭을 닫을까요?")) { return false }
        return App.current.editors.contains { $0 !== self && $0.doc.id == doc.id } || confirmClose()
    }
    func windowDidResignMain(_ notification: Notification) { stopPlayback() }
    func windowDidBecomeMain(_ notification: Notification) { App.current.changed() }
    func disposeView() {
        if parentEditor != nil { doc.closed = true }
        loading?.invalidate()
        measurement?.invalidate()
        stopPlayback()
        playback?.invalidate()
        comparison?.disposeView()
        comparison = nil
    }
    func windowWillClose(_ notification: Notification) {
        disposeView()
        App.current.remove(self)
    }
}
