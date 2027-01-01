import AppKit

@MainActor
final class Seere {
    private var listening = false
    private var sender: Editor?
    private var original = false
    func listen() {
        guard !App.isTesting else { return }
        do {
            _ = try Core.call("listen")
            listening = true
        } catch { App.current.active?.status.stringValue = error.localizedDescription }
    }

    func send(_ e: Editor, selection: Bool) {
        guard sender == nil, e.commit() else { return }
        var action = selection ? "selection" : "original"
        var mode = e.doc.format.rawValue
        if !e.doc.format.table {
            let format = NSAlert()
            format.messageText = L("区切り文字を選んでください", "Choose delimiter", "选择分隔符", "구분 기호 선택")
            for title in ["CSV", "TSV", L("キャンセル", "Cancel", "取消", "취소")] { format.addButton(withTitle: title) }
            switch format.runModal() {
            case .alertFirstButtonReturn: mode = "csv"
            case .alertSecondButtonReturn: mode = "tsv"
            default: return
            }
        }
        if !selection && (e.doc.dirty || e.doc.url == nil) {
            let alert = NSAlert()
            alert.messageText = L("変更をseereで開く", "Open changes in seere", "在 seere 中打开更改", "seere에서 변경 열기")
            alert.addButton(withTitle: L("保存して開く", "Save and Open", "保存并打开", "저장 후 열기"))
            alert.addButton(withTitle: L("一時コピーを送信", "Send Temporary Copy", "发送临时副本", "임시 복사본 전송"))
            alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
            switch alert.runModal() {
            case .alertFirstButtonReturn: guard e.save() else { return }
            case .alertSecondButtonReturn: action = "copy"
            default: return
            }
        }
        var args = e.selectionBytes
        args["mode"] = mode
        args["action"] = action
        args["simple"] = e.simple
        args["header"] = selection ? 0 : e.header
        args["path"] = Prefs.string("seere_path")
        do {
            try e.doc.call("send", args)
            sender = e
            original = action == "original"
            e.status.stringValue = L("seere に送信中…", "Sending to seere…", "正在发送至 seere…", "seere로 보내는 중…")
        } catch { App.current.report(error) }
    }
    func poll() {
        if let e = sender {
            do {
                let reply = try Core.call("sent", ["id": e.doc.id, "flag": original])
                if !reply.flag("pending") {
                    sender = nil
                    e.status.stringValue =
                        reply.flag("legacy")
                        ? L("seere にパスのみ送信", "Sent path only", "仅发送路径", "경로만 전송됨")
                        : L("seere で開きました", "Opened in seere", "已在 seere 打开", "seere에서 열림")
                }
            } catch {
                sender = nil
                App.current.report(error)
            }
        }
        guard listening, NSApp.modalWindow == nil else { return }
        do {
            let result = try Core.call("receive")
            if result.flag("offer") { try receive(result) }
        } catch {
            _ = try? Core.call("answer", ["text": error.localizedDescription])
            App.current.active?.status.stringValue = error.localizedDescription
        }
    }
    func receive(_ result: Fields) throws {
        guard let format = Format(rawValue: result.string("mode")), format.table else {
            throw Failure("CSV / TSV")
        }
        let existing = result["id"] != nil
        let e: Editor
        if let data = result["file"] as? Fields {
            e = App.current.add(
                Document(data), view: ["mode": format.rawValue, "header": result.int("header"), "layout": 1])
        } else if let open = App.current.editors.first(where: { $0.doc.id == result.int("id") }) {
            e = open
            if result.flag("changed") || e.simple || e.doc.format != format || e.header != result.int("header") {
                let warning = L(
                    "開いている書類の内容または設定が異なります。", "The open document or its settings differ.", "已打开的文档或设置不同。",
                    "문서 또는 설정이 다릅니다.")
                if confirm(
                    warning,
                    L("変更を保ったまま表示しますか？", "Show it without replacing changes?", "保留更改并显示？", "변경 내용을 유지하고 표시할까요?"))
                {
                    e.window?.makeKeyAndOrderFront(nil)
                }
                _ = try Core.call("answer", ["text": warning])
                return
            }
        } else {
            throw Failure("Closed")
        }
        e.window?.makeKeyAndOrderFront(nil)
        if result["start"] != nil {
            e.perform("position", ["start": result.int("start"), "end": result.int("end")])
            e.inspector.highlightSelection()
        }
        _ = try Core.call("answer", ["id": e.doc.id, "flag": existing, "count": result["start"] == nil ? 0 : 1])
    }
}

extension Settings {
    @objc func pickSeere() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        if panel.runModal() == .OK, let url = panel.url {
            let binary = url.pathExtension == "app" ? Bundle(url: url)?.executableURL : url
            guard let path = binary?.path else { return }
            do {
                _ = try Core.call("validateSeere", ["path": path])
                Prefs.values["seere_path"] = path
                try Prefs.save()
                reload()
            } catch { App.current.report(error) }
        }
    }
    @objc func resetSeere() {
        Prefs.values["seere_path"] = ""
        do {
            try Prefs.save()
            reload()
        } catch { App.current.report(error) }
    }
    @objc func showKeys() { App.current.shortcuts.showWindow(nil) }
}
