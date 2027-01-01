import AppKit

@_cdecl("nisaba_trash")
func moveToTrash(_ path: UnsafePointer<CChar>) -> Bool {
    guard let value = String(validatingUTF8: path) else { return false }
    do {
        try FileManager.default.trashItem(at: URL(fileURLWithPath: value), resultingItemURL: nil)
        return true
    } catch { return false }
}

@MainActor func copyText(_ text: String) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(text, forType: .string)
}

extension Editor {
    func togglePin() {
        pinned.toggle()
        if let win = window, let group = win.tabGroup, group.windows.count > 1 {
            group.removeWindow(win)
            group.insertWindow(win, at: pinned ? 0 : group.windows.count)
            group.selectedWindow = win
        }
        update()
        App.current.changed()
    }
    func splitCommand(_ id: String) {
        switch id {
        case "view.focusOther":
            if let comparison {
                window?.makeFirstResponder(window?.firstResponder === source ? comparison.source : source)
                return
            }
            if layout != 1 { setLayout(1) }
            if window?.firstResponder === source {
                if doc.format == .text {
                    window?.makeFirstResponder(second)
                } else if doc.format == .markdown {
                    window?.makeFirstResponder(inspector.preview)
                } else {
                    window?.makeFirstResponder(inspector.table)
                }
            } else {
                window?.makeFirstResponder(source)
            }
        case "view.single": if comparison != nil { removeComparison() } else { setLayout(0) }
        default:
            comparisonSplit.isVertical = id == "view.splitRight"
            if let comparison {
                compare(comparison.doc, page: comparison.doc.state.int("start"))
            } else if doc.streamed || doc.format != .text {
                compare(doc, page: doc.state.int("start"))
            } else {
                panes.isVertical = comparisonSplit.isVertical
                setLayout(1)
            }
        }
    }
    func navigate(_ id: String) {
        if layout == 2 { setLayout(1) }
        let view = current
        let text = view.string as NSString
        let range = view.selectedRange()
        if id.hasPrefix("edit.cursor") {
            guard !recording, !view.hasMarkedText() else { return }
            var positions = view.inputRanges.map { $0.rangeValue }
            let up = id == "edit.cursorUp"
            let at = (up ? positions.first : positions.last)?.location ?? 0
            let line = text.lineRange(for: NSRange(location: at, length: 0))
            let offset = up ? line.location - 1 : NSMaxRange(line)
            guard offset >= 0, offset <= text.length else { return }
            var begin = 0
            var end = 0
            text.getLineStart(&begin, end: nil, contentsEnd: &end, for: NSRange(location: offset, length: 0))
            let next = min(end, begin + at - line.location)
            let safe = next < text.length ? text.rangeOfComposedCharacterSequence(at: next).location : next
            if !positions.contains(where: { $0.location == safe }) {
                positions.append(NSRange(location: safe, length: 0))
            }
            view.inputRanges = positions.sorted { $0.location < $1.location }.map { NSValue(range: $0) }
            view.scrollRangeToVisible(NSRange(location: safe, length: 0))
            return
        }
        let first = id.lowercased().hasSuffix("first")
        let extend = id.contains("select")
        if doc.streamed && !extend { perform("page", ["action": first ? "first" : "last"]) }
        let end = view.string.utf16.count
        let target =
            first
            ? NSRange(location: 0, length: extend ? NSMaxRange(range) : 0)
            : NSRange(location: extend ? range.location : end, length: extend ? end - range.location : 0)
        view.setSelectedRange(target)
        view.scrollRangeToVisible(NSRange(location: first ? 0 : end, length: 0))
    }
    func toggleInline() {
        inlinePreview.toggle()
        setLayout(0)
        updateInline()
    }
    func updateInline() {
        guard let manager = source.layoutManager else { return }
        let full = NSRange(location: 0, length: source.string.utf16.count)
        for key in [
            NSAttributedString.Key.foregroundColor, .backgroundColor, .underlineStyle, .strikethroughStyle,
        ] {
            manager.removeTemporaryAttribute(key, forCharacterRange: full)
        }
        guard doc.format == .markdown, let marks = (try? doc.call("marks"))?["marks"] as? [[Any]] else { return }
        let active = (source.string as NSString).lineRange(for: source.selectedRange())
        for mark in marks {
            let range = doc.text.range(bytes: mark[0] as! Int, mark[1] as! Int)
            guard NSMaxRange(range) <= full.length else { continue }
            if inlinePreview && mark[3] as! Bool && NSIntersectionRange(active, range).length == 0 {
                manager.addTemporaryAttribute(.foregroundColor, value: NSColor.clear, forCharacterRange: range)
                continue
            }
            switch mark[2] as! String {
            case "Strike": manager.addTemporaryAttribute(.strikethroughStyle, value: 1, forCharacterRange: range)
            case "Link": manager.addTemporaryAttribute(.underlineStyle, value: 1, forCharacterRange: range)
            case "Code":
                manager.addTemporaryAttribute(
                    .backgroundColor, value: NSColor.quaternaryLabelColor, forCharacterRange: range)
            case "Marker":
                manager.addTemporaryAttribute(
                    .foregroundColor, value: NSColor.secondaryLabelColor, forCharacterRange: range)
            default:
                manager.addTemporaryAttribute(
                    .foregroundColor, value: NSColor.controlAccentColor, forCharacterRange: range)
            }
        }
    }
}

extension App {
    func recoveryPanel() {
        let alert = NSAlert()
        alert.messageText = CommandNames.title("session.recovery")
        let names = editors.filter { $0.doc.dirty }.compactMap { $0.window?.title }
        alert.informativeText =
            (Prefs.bool("session")
                ? L(
                    "復元は有効です。未保存の内容とパスを平文で保存します。",
                    "Recovery is on. Unsaved text and paths are stored in plain text.", "恢复已启用，未保存的内容以明文存储。",
                    "복구 사용 중. 일반 텍스트로 저장됩니다.") : L("復元は無効です", "Recovery is off", "恢复已关闭", "복구 꺼짐")) + "\n\n"
            + names.joined(separator: "\n")
        alert.addButton(withTitle: L("今すぐ記録", "Checkpoint Now", "立即记录", "지금 기록")).isEnabled = Prefs.bool("session")
        alert.addButton(withTitle: L("フォルダを表示", "Show in Finder", "显示文件夹", "폴더 보기"))
        alert.addButton(withTitle: L("閉じる", "Close", "关闭", "닫기"))
        switch alert.runModal() {
        case .alertFirstButtonReturn: checkpoint()
        case .alertSecondButtonReturn:
            if let root = Prefs.root { NSWorkspace.shared.open(root.appendingPathComponent("swift-recovery")) }
        default: break
        }
    }
}

extension Settings {
    private static let names = [
        "lineNumbers": "display.margin", "invisibles": "display.visible", "ruler": "display.ruler",
        "guide": "display.guide",
    ]
    private static let codes = ["utf8", "utf8_bom", "utf16_le", "utf16_be", "cp932", "euc_jp"]
    static func portable(includeKeys: Bool = false) throws -> Data {
        let entries = Prefs.defaults.keys.sorted().filter { !["seere_path", "rulerMode", "margin"].contains($0) }
            .map { key -> Fields in
                var value = Prefs.values[key]!
                switch key {
                case "mode": value = Prefs.string(key).capitalized
                case "encoding": value = codes[Prefs.encodings.firstIndex(of: Prefs.string(key)) ?? 0]
                case "lineNumbers": value = Prefs.bool(key) ? Prefs.string("margin") : "off"
                case "ruler": value = Prefs.bool(key) ? Prefs.string("rulerMode") : "off"
                default: break
                }
                return ["id": names[key] ?? key, "value": value]
            }
        var bundle: Fields = ["version": 1, "settings": entries]
        if includeKeys {
            let map = App.current.shortcuts.map
            let bindings: [Fields] = map.keys.sorted().map { ["id": $0, "keys": map[$0]!] }
            bundle["keymap"] = ["version": 1, "bindings": bindings] as Fields
        }
        return try JSONSerialization.data(withJSONObject: bundle, options: [.prettyPrinted, .sortedKeys])
    }
    @objc func exportSettings() {
        let panel = NSSavePanel()
        let include = NSButton(checkboxWithTitle: Settings.includeShortcuts, target: nil, action: nil)
        panel.accessoryView = include
        panel.nameFieldStringValue = "nisaba-settings.json"
        if panel.runModal() == .OK, let url = panel.url {
            do {
                try Settings.portable(includeKeys: include.state == .on).write(
                    to: url, options: .withoutOverwriting)
            } catch { App.current.report(error) }
        }
    }
    @objc func importSettings() {
        let panel = NSOpenPanel()
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            guard let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size <= 1024 * 1024,
                let data = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? Fields,
                data.int("version") == 1,
                let entries = data["settings"] as? [Fields]
            else { throw Failure("Invalid settings") }
            var next = Prefs.values
            var seen = Set<String>()
            for entry in entries {
                let id = entry.string("id")
                let key = Settings.names.first { $0.value == id }?.key ?? id
                guard key != "seere_path", let expected = Prefs.defaults[key], var value = entry["value"] else {
                    continue
                }
                guard seen.insert(key).inserted else { throw Failure("Duplicate setting") }
                if key == "mode" { value = entry.string("value").lowercased() }
                if key == "encoding", let i = Settings.codes.firstIndex(of: entry.string("value")) {
                    value = Prefs.encodings[i]
                }
                if key == "lineNumbers" || key == "ruler" {
                    let choice = entry.string("value")
                    let valid =
                        key == "lineNumbers" ? ["number", "chars", "bytes", "off"] : ["column", "byte", "off"]
                    guard valid.contains(choice) else { throw Failure(key) }
                    value = choice != "off"
                    if choice != "off" { next[key == "lineNumbers" ? "margin" : "rulerMode"] = choice }
                }
                if expected is String && !(value is String) { throw Failure(key) }
                if let options = choices[key],
                    !options.contains(where: { String(describing: $0) == String(describing: value) })
                {
                    seen.remove(key)
                    continue
                }
                if expected is Bool && !(value is Bool) { throw Failure(key) }
                next[key] = value
            }
            let keys = data["keymap"] as? Fields
            var detail = seen.sorted().joined(separator: ", ")
            detail += "\n" + L("除外", "Skipped", "跳过", "건너뜀") + "  " + String(entries.count - seen.count)
            if let keys {
                let skipped = try App.current.shortcuts.bundledKeys(keys, applyChanges: false)
                detail +=
                    "\n" + Settings.includeShortcuts + "  (" + L("除外", "Skipped", "跳过", "건너뜀") + " "
                    + String(skipped) + ")"
            }
            guard confirm(L("設定を読み込みますか？", "Import settings?", "导入设置？", "설정을 가져올까요?"), detail) else { return }
            let old = Prefs.values
            Prefs.values = next
            do {
                try Prefs.save()
                if let keys { try App.current.shortcuts.bundledKeys(keys, applyChanges: true) }
            } catch {
                Prefs.values = old
                try Prefs.save()
                throw error
            }
            reload()
            for key in ["language", "header", "session"] { App.current.settingsChanged(key) }
        } catch { App.current.report(error) }
    }
}

extension Editor {
    func pasteAsTable() {
        guard let text = NSPasteboard.general.string(forType: .string) else { return }
        let alert = NSAlert()
        alert.messageText = CommandNames.title("markdown.pasteTable")
        let delimiter = NSPopUpButton()
        delimiter.addItems(withTitles: ["CSV", "TSV"])
        delimiter.selectItem(at: text.contains("\t") ? 1 : 0)
        let align = NSPopUpButton()
        align.addItems(withTitles: [
            L("既定", "Default", "默认", "기본"), L("左揃え", "Left", "左", "왼쪽"), L("中央揃え", "Center", "居中", "가운데"),
            L("右揃え", "Right", "右", "오른쪽"),
        ])
        let header = NSButton(
            checkboxWithTitle: L("先頭行を見出しにする", "First row as header", "首行作为标题", "첫 행을 머리글로"), target: nil,
            action: nil)
        header.state = Prefs.bool("header") ? .on : .off
        let breaks = NSButton(
            checkboxWithTitle: L(
                "セル内改行を <br> に変換", "Convert cell breaks to <br>", "单元格换行转为 <br>", "셀 줄바꿈을 <br>로 변환"), target: nil,
            action: nil)
        let box = NSStackView(views: [NSStackView(views: [delimiter, align]), header, breaks])
        box.orientation = .vertical
        box.alignment = .leading
        box.frame.size = box.fittingSize
        alert.accessoryView = box
        alert.addButton(withTitle: L("貼り付け", "Paste", "粘贴", "붙여넣기"))
        alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
        if alert.runModal() == .alertFirstButtonReturn {
            perform(
                "pasteTable",
                [
                    "text": text, "mode": delimiter.indexOfSelectedItem == 0 ? "csv" : "tsv",
                    "flag": header.state == .on, "simple": breaks.state == .on,
                    "action": ["default", "left", "center", "right"][align.indexOfSelectedItem],
                ])
        }
    }
}
