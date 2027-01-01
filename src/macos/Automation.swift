import AppKit

extension Editor {
    var selectionBytes: Fields {
        let range = current.selectedRange()
        return ["start": doc.text.byteOffset(range.location), "end": doc.text.byteOffset(NSMaxRange(range))]
    }
    func toggleRecording() {
        if recording {
            recording = false
            if !steps.isEmpty { App.current.macros.present(self) }
        } else {
            guard
                steps.isEmpty
                    || confirm(
                        L("未保存の記録を破棄しますか？", "Discard the unsaved recording?", "放弃未保存的录制？", "저장하지 않은 기록을 버릴까요?"))
            else { return }
            steps = []
            recording = true
            window?.makeFirstResponder(current)
        }
        updateStatus()
    }
    func recordCommand(_ selector: Selector) {
        guard recording else { return }
        let action = NSStringFromSelector(selector).replacingOccurrences(of: ":", with: "")
        let movement = action.replacingOccurrences(of: "AndModifySelection", with: "")
        let names = [
            "moveLeft": "Left", "moveRight": "Right", "moveUp": "Up", "moveDown": "Down",
            "moveToBeginningOfLine": "Home", "moveToEndOfLine": "End", "moveToBeginningOfDocument": "First",
            "moveToEndOfDocument": "Last",
            "moveToLeftEndOfLine": "Home", "moveToRightEndOfLine": "End",
        ]
        if let motion = names[movement] {
            steps.append(["Move": ["motion": motion, "extend": movement != action] as Fields])
        }
        if action == "selectAll" { steps.append("SelectAll") }
        if action == "deleteForward" || action == "deleteBackward" { deleteDirection = action == "deleteBackward" }
    }
    func play(_ name: String = "", count: Int = 1, toEnd: Bool = false) {
        guard !recording, playback == nil, commit() else { return }
        if name.isEmpty && steps.isEmpty {
            App.current.macros.present(self)
            return
        }
        var args = selectionBytes
        args["name"] = name
        args["data"] = steps
        args["count"] = max(1, min(10000, count))
        args["flag"] = toEnd
        args["column"] = Prefs.number("tab_width")
        do {
            try doc.call("play", args)
            current.isEditable = false
            source.isEditable = false
            second?.isEditable = false
            status.stringValue = L(
                "マクロ実行中　Escで停止", "Running macro · Esc to stop", "宏执行中 · Esc 停止", "매크로 실행 중 · Esc 중지")
            playback = Timer.scheduledTimer(
                timeInterval: 0.04, target: self, selector: #selector(pollPlayback), userInfo: nil, repeats: true)
        } catch { App.current.report(error) }
    }
    @objc func pollPlayback() {
        do {
            let data = try doc.call("played")
            if data.flag("pending") { return }
            finishPlayback()
            applyResponse(data)
        } catch {
            finishPlayback()
            App.current.report(error)
        }
    }
    private func finishPlayback() {
        playback?.invalidate()
        playback = nil
        source.isEditable = true
        second?.isEditable = true
    }
    func stopPlayback() { if playback != nil { _ = try? doc.call("stop") } }
}

final class MacrosPanel: ToolPanel, NSTableViewDataSource, NSTableViewDelegate {
    private let listView = NSTableView()
    private weak var editor: Editor?
    let name = NSTextField()
    let key = NSPopUpButton()
    private let count = NSTextField(string: "1")
    private let end = NSButton(checkboxWithTitle: L("末尾まで", "To End", "到末尾", "끝까지"), target: nil, action: nil)
    private var items: [Fields] { App.current.library }
    init() {
        super.init(L("マクロ", "Macros", "宏", "매크로"), width: 590, height: 405)
        name.placeholderString = L("記録の名前", "Recording name", "录制名称", "기록 이름")
        name.target = self
        name.action = #selector(saveRecording)
        key.addItems(withTitles: [L("キーなし", "No shortcut", "无快捷键", "단축키 없음")] + (1...9).map { "⌘\($0)" })
        row(name, key, button(L("記録を保存", "Save Recording", "保存录制", "기록 저장"), #selector(saveRecording)))
        listView.dataSource = self
        listView.delegate = self
        listView.doubleAction = #selector(play)
        list(listView)
        row(
            button(L("キーを変更", "Set Shortcut", "更改快捷键", "단축키 변경"), #selector(bindKey)),
            button(L("削除…", "Delete…", "删除…", "삭제…"), #selector(deleteMacro)), NSView(),
            NSTextField(labelWithString: L("回数", "Runs", "次数", "횟수")), count, end,
            button(L("再生", "Play", "播放", "재생"), #selector(play)))
        count.widthAnchor.constraint(equalToConstant: 56).isActive = true
        row(note)
        let warning = NSTextField(
            wrappingLabelWithString: L(
                "入力や貼り付け、検索語を含む記録はこのMacに平文で保存されます。",
                "Saved macros contain typed text, pasted text and searches in plain text.", "录制内容以明文保存在本机。",
                "입력 및 검색 내용이 일반 텍스트로 저장됩니다."))
        warning.font = .systemFont(ofSize: 11)
        row(warning)
    }
    required init?(coder: NSCoder) { fatalError() }
    func present(_ e: Editor) {
        editor = e
        listView.reloadData()
        message("\(e.steps.count) " + L("操作を記録", "steps recorded", "步", "단계"))
        if !e.steps.isEmpty { listView.deselectAll(nil) }
        showWindow(nil)
        window?.makeFirstResponder(name)
    }
    func numberOfRows(in tableView: NSTableView) -> Int { items.count }
    func tableView(_ view: NSTableView, objectValueFor col: NSTableColumn?, row: Int) -> Any? {
        let item = items[row]
        let slot = item.int("key")
        return item.string("name") + "     ·     \(item.int("steps")) " + L("操作", "steps", "步", "단계")
            + (slot > 0 ? "     ⌘\(slot)" : "")
    }
    func tableViewSelectionDidChange(_ notification: Notification) {
        if items.indices.contains(listView.selectedRow) {
            key.selectItem(at: items[listView.selectedRow].int("key"))
        }
    }
    private func change(_ action: String) {
        guard let editor, !editor.doc.closed else { return }
        let index = listView.selectedRow
        let slot = key.indexOfSelectedItem
        var args: Fields = ["action": action, "count": slot]
        if action == "save" {
            guard !editor.recording, !editor.steps.isEmpty else {
                message(L("記録を停止してください", "Stop recording first", "先停止录制", "기록을 중지하세요"))
                return
            }
            args["name"] = name.stringValue
            args["data"] = editor.steps
        } else {
            guard items.indices.contains(index) else { return }
            args["name"] = items[index].string("id")
            args["row"] = index
            if action == "delete"
                && !confirm(L("マクロを削除しますか？", "Delete macro?", "删除宏？", "매크로를 삭제할까요?"), items[index].string("name"))
            {
                return
            }
        }
        if action != "delete" && slot > 0, let owner = App.current.shortcuts.owner("Ctrl+\(slot)"),
            owner != args.string("name")
        {
            message(L("使用中のキーです", "Shortcut in use", "快捷键已使用", "이미 사용 중인 키입니다") + " · " + owner)
            return
        }
        do {
            let result = try Core.call("macro", args)
            App.current.library = result["items"] as? [Fields] ?? []
            if action == "save" {
                editor.steps = []
                name.stringValue = ""
            }
            App.current.installMenu()
            listView.reloadData()
            if !items.isEmpty {
                listView.selectRowIndexes(
                    IndexSet(integer: action == "save" ? items.count - 1 : min(index, items.count - 1)),
                    byExtendingSelection: false)
            }
            message(result.string("warning"))
        } catch { message(error.localizedDescription) }
    }
    @objc func saveRecording() { change("save") }
    @objc private func bindKey() { change("bind") }
    @objc private func deleteMacro() { change("delete") }
    @objc private func play() {
        guard let editor, !editor.doc.closed else { return }
        let id = items.indices.contains(listView.selectedRow) ? items[listView.selectedRow].string("id") : ""
        close()
        editor.window?.makeKeyAndOrderFront(nil)
        editor.play(id, count: count.integerValue, toEnd: end.state == .on)
    }
}
