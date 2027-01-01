import AppKit

@MainActor
private var tools: [String: (String, String)] {
    [
        "sidebar": (L("サイドバー", "Sidebar", "侧边栏", "사이드바"), "sidebar.left"),
        "new": (L("新規タブ", "New Tab", "新建标签页", "새 탭"), "plus"),
        "open": (L("開く…", "Open…", "打开…", "열기…"), "folder"),
        "save": (L("保存", "Save", "保存", "저장"), "square.and.arrow.down"),
        "undo": (L("元に戻す", "Undo", "撤销", "실행 취소"), "arrow.uturn.backward"),
        "redo": (L("やり直す", "Redo", "重做", "다시 실행"), "arrow.uturn.forward"),
        "find": (L("検索…", "Find…", "查找…", "찾기…"), "magnifyingglass"),
        "seere.open": (CommandNames.title("seere.open"), "tablecells"),
        "settings": (L("設定…", "Settings…", "设置…", "설정…"), "gearshape"),
    ]
}

@MainActor
private var layouts: [String] {
    [L("ソース", "Source", "源文本", "원본"), L("分割", "Split", "拆分", "분할"), L("プレビュー", "Preview", "预览", "미리 보기")]
}

extension Editor: NSToolbarDelegate, NSToolbarItemValidation {
    func target(for id: String) -> Editor {
        if [
            "save", "saveAs", "utf8", "cut", "copy", "paste", "all", "undo", "redo", "find", "replace", "next",
            "previous", "line", "pretty", "compact", "seere.open", "seere.selection", "file.copyPath",
        ].contains(id) || id.hasPrefix("edit.") || id.hasPrefix("md.") {
            return focusedEditor
        }
        return self
    }
    func installToolbar() {
        let bar = NSToolbar(identifier: "nisaba.editor")
        bar.displayMode = .iconOnly
        bar.delegate = self
        switcher = nil
        window?.toolbar = bar
        bar.isVisible = Prefs.bool("toolbar")
    }
    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        var ids: [NSToolbarItem.Identifier] = [
            .init("sidebar"), .init("new"), .init("open"), .init("save"), .flexibleSpace,
        ]
        ids += [.init("layout"), .flexibleSpace]
        if doc.format.table && Prefs.bool("seere_button") { ids.append(.init("seere.open")) }
        return ids + [.init("undo"), .init("redo"), .init("find"), .init("settings")]
    }
    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }
    func toolbar(
        _ toolbar: NSToolbar, itemForItemIdentifier identifier: NSToolbarItem.Identifier,
        willBeInsertedIntoToolbar flag: Bool
    ) -> NSToolbarItem? {
        if identifier.rawValue == "layout" {
            var titles = layouts
            if doc.format == .text { titles.removeLast() } else { titles[2] = doc.format.paneTitle }
            let group = NSToolbarItemGroup(
                itemIdentifier: identifier, titles: titles, selectionMode: .selectOne,
                labels: nil, target: self, action: #selector(toggleLayout(_:)))
            group.label = titles.joined(separator: " / ")
            group.visibilityPriority = .high
            group.selectedIndex = min(layout, titles.count - 1)
            switcher = group
            return group
        }
        guard let (title, icon) = tools[identifier.rawValue] else { return nil }
        let item = NSToolbarItem(itemIdentifier: identifier)
        item.label = title
        item.toolTip = title
        item.image = NSImage(systemSymbolName: icon, accessibilityDescription: title)
        item.target = self
        item.action = #selector(clicked(_:))
        return item
    }
    @objc private func toggleLayout(_ sender: NSToolbarItemGroup) { setLayout(sender.selectedIndex) }
    @objc private func clicked(_ sender: NSToolbarItem) {
        App.current.run(sender.itemIdentifier.rawValue, in: self)
    }
    func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
        let id = item.itemIdentifier.rawValue
        return !["undo", "redo"].contains(id) || focusedEditor.doc.state.flag(id)
    }
}

extension App: NSMenuItemValidation {
    func installMenu() {
        let root = NSMenu()
        func submenu(_ title: String, _ parent: NSMenu? = nil) -> NSMenu {
            let item = (parent ?? root).addItem(withTitle: title, action: nil, keyEquivalent: "")
            let child = NSMenu(title: title)
            item.submenu = child
            return child
        }
        func add(
            _ menu: NSMenu, _ id: String, _ key: String = "", _ title: String? = nil,
            _ modifiers: NSEvent.ModifierFlags = .command, native: Selector? = nil
        ) {
            let item = menu.addItem(
                withTitle: title ?? tools[id]!.0, action: native ?? #selector(trigger(_:)), keyEquivalent: key)
            item.identifier = NSUserInterfaceItemIdentifier(id)
            item.keyEquivalentModifierMask = modifiers
            if native == nil { item.target = self }
        }
        func group(_ menu: NSMenu, _ ids: [String]) {
            menu.addItem(.separator())
            for id in ids { add(menu, id, "", CommandNames.title(id)) }
        }
        let app = submenu("nisaba")
        add(
            app, "about", "", L("nisabaについて", "About nisaba", "关于 nisaba", "nisaba 정보"),
            native: #selector(NSApplication.orderFrontStandardAboutPanel(_:)))
        app.addItem(.separator())
        add(app, "settings", ",")
        group(app, ["app.keyboard", "session.recovery"])
        app.addItem(.separator())
        NSApp.servicesMenu = submenu(L("サービス", "Services", "服务", "서비스"), app)
        add(
            app, "hide", "h", L("nisabaを隠す", "Hide nisaba", "隐藏 nisaba", "nisaba 가리기"),
            native: #selector(NSApplication.hide(_:)))
        add(
            app, "quit", "q", L("nisabaを終了", "Quit nisaba", "退出 nisaba", "nisaba 종료"),
            native: #selector(NSApplication.terminate(_:)))
        let file = submenu(L("ファイル", "File", "文件", "파일"))
        add(file, "new", "t")
        add(file, "document", "n", L("新規書類", "New Document", "新建文档", "새 문서"))
        add(file, "window", "n", L("新規ウィンドウ", "New Window", "新建窗口", "새 윈도우"), [.command, .shift])
        add(file, "open", "o")
        add(file, "folder", "o", L("フォルダを開く…", "Open Folder…", "打开文件夹…", "폴더 열기…"), [.command, .shift])
        file.addItem(.separator())
        add(file, "close", "w", L("閉じる", "Close", "关闭", "닫기"), native: #selector(NSWindow.performClose(_:)))
        add(file, "save", "s")
        add(file, "saveAs", "s", L("別名で保存…", "Save As…", "另存为…", "다른 이름으로 저장…"), [.command, .shift])
        add(file, "utf8", "", L("UTF-8で別名保存…", "Save As UTF-8…", "另存为 UTF-8…", "UTF-8로 저장…"))
        group(file, ["file.reveal", "file.copyPath", "file.actions", "folder.refresh"])
        group(file, ["seere.open", "seere.selection"])
        add(file, "stream", "", L("読み込みを一時停止／再開", "Pause or Resume Loading", "暂停或继续加载", "로드 일시 정지 또는 계속"))
        let edit = submenu(L("編集", "Edit", "编辑", "편집"))
        add(edit, "undo", "z")
        add(edit, "redo", "z", nil, [.command, .shift])
        edit.addItem(.separator())
        add(edit, "cut", "x", L("カット", "Cut", "剪切", "오려두기"), native: #selector(NSText.cut(_:)))
        add(edit, "copy", "c", L("コピー", "Copy", "复制", "복사"), native: #selector(NSText.copy(_:)))
        add(edit, "paste", "v", L("ペースト", "Paste", "粘贴", "붙여넣기"), native: #selector(NSText.paste(_:)))
        add(edit, "all", "a", L("すべて選択", "Select All", "全选", "전체 선택"), native: #selector(NSText.selectAll(_:)))
        edit.addItem(.separator())
        add(edit, "find", "f")
        add(edit, "replace", "f", L("検索と置換…", "Find and Replace…", "查找和替换…", "찾기 및 바꾸기…"), [.command, .option])
        add(edit, "next", "g", L("次を検索", "Find Next", "查找下一个", "다음 찾기"))
        add(edit, "previous", "g", L("前を検索", "Find Previous", "查找上一个", "이전 찾기"), [.command, .shift])
        add(edit, "line", "l", L("指定行へ移動…", "Go to Line…", "转到行…", "줄로 이동…"))
        add(edit, "grep", "f", CommandNames.title("search.grep"), [.command, .shift])
        group(
            edit,
            ["edit.cursorUp", "edit.cursorDown", "edit.first", "edit.last", "edit.selectFirst", "edit.selectLast"])
        let view = submenu(L("表示", "View", "显示", "보기"))
        add(view, "palette", "p", L("コマンドパレット…", "Command Palette…", "命令面板…", "명령 팔레트…"), [.command, .shift])
        let mode = submenu(L("書類の形式", "Document Format", "文档格式", "문서 형식"), view)
        for f in Format.allCases { add(mode, "format." + f.rawValue, "", f.title) }
        for (i, name) in layouts.enumerated() {
            add(view, "layout.\(i)", String(i + 1), name, [.command, .option])
        }
        view.addItem(.separator())
        add(view, "sidebar", "b", nil, [.command, .option])
        add(view, "wrap", "", L("行を折り返す", "Wrap Lines", "自动换行", "자동 줄바꿈"))
        add(view, "lineNumbers", "", L("行番号", "Line Numbers", "行号", "줄 번호"))
        add(view, "invisibles", "", L("空白記号を表示", "Show Invisibles", "显示不可见字符", "공백 문자 표시"))
        group(view, ["view.toolbar", "view.display", "view.ruler", "view.guide"])
        group(view, ["view.splitRight", "view.splitBelow", "view.single", "view.focusOther", "view.window"])
        add(view, "view.compare", "", L("並べて表示…", "Show Side by Side…", "并排显示…", "나란히 보기…"))
        let format = submenu(L("書式", "Format", "格式", "서식"))
        add(format, "pretty", "", L("JSONを整形", "Pretty Print JSON", "格式化 JSON", "JSON 정렬"))
        add(format, "compact", "", L("JSONを圧縮", "Compact JSON", "压缩 JSON", "JSON 압축"))
        let grid = submenu("CSV / TSV", format)
        group(grid, ["table.simple", "table.header", "table.source", "table.split", "table.table"])
        let json = submenu("JSON", format)
        group(
            json,
            [
                "json.source", "json.split", "json.tree", "json.copyPath", "json.edit", "json.issue",
                "json.nextIssue", "json.expand",
            ])
        let md = submenu("Markdown", format)
        for (id, key, title) in [
            ("heading", "", L("見出し", "Heading", "标题", "제목")), ("bold", "b", L("太字", "Bold", "粗体", "굵게")),
            ("italic", "i", L("斜体", "Italic", "斜体", "기울임꼴")), ("code", "", L("コード", "Code", "代码", "코드")),
            ("strike", "", L("取り消し線", "Strikethrough", "删除线", "취소선")), ("link", "k", L("リンク", "Link", "链接", "링크")),
            ("task", "", L("タスク", "Task", "任务", "작업")), ("indent", "]", L("インデント", "Indent", "缩进", "들여쓰기")),
            ("outdent", "[", L("インデントを戻す", "Outdent", "减少缩进", "내어쓰기")),
        ] { add(md, "md." + id, key, title) }
        add(md, "pasteTable", "", L("表としてペースト", "Paste as Table", "粘贴为表格", "표로 붙여넣기"))
        group(
            md,
            [
                "markdown.image", "markdown.source", "markdown.split", "markdown.preview", "markdown.inline",
                "markdown.outline", "markdown.refresh", "markdown.auto",
            ])
        group(md, ["markdown.copyCsv", "markdown.copyTsv", "markdown.copyCsvSource", "markdown.copyTsvSource"])
        let macro = submenu(L("マクロ", "Macro", "宏", "매크로"), format)
        add(macro, "macro.toggle", "m", CommandNames.title("macro.toggle"), [.command, .shift])
        add(macro, "record", "\u{f709}", L("入力を記録", "Record Input", "录制输入", "입력 기록"), [])
        add(macro, "play", "\u{f70a}", L("繰り返す…", "Repeat…", "重复…", "반복…"), [])
        group(macro, ["macro.untilEnd"])
        for entry in library {
            let key = entry.int("key")
            add(macro, entry.string("id"), key > 0 ? String(key) : "", entry.string("name"))
        }
        let window = submenu(L("ウィンドウ", "Window", "窗口", "윈도우"))
        add(
            window, "minimize", "m", L("しまう", "Minimize", "最小化", "최소화"),
            native: #selector(NSWindow.performMiniaturize(_:)))
        add(window, "zoom", "", L("拡大／縮小", "Zoom", "缩放", "확대/축소"), native: #selector(NSWindow.performZoom(_:)))
        add(
            window, "prevTab", "[", L("前のタブ", "Previous Tab", "上一个标签页", "이전 탭"), [.command, .shift],
            native: #selector(NSWindow.selectPreviousTab(_:)))
        add(
            window, "nextTab", "]", L("次のタブ", "Next Tab", "下一个标签页", "다음 탭"), [.command, .shift],
            native: #selector(NSWindow.selectNextTab(_:)))
        add(
            window, "detach", "", L("タブを新しいウィンドウに移動", "Move Tab to New Window", "移到新窗口", "새 윈도우로 이동"),
            native: #selector(NSWindow.moveTabToNewWindow(_:)))
        add(
            window, "merge", "", L("すべてのウィンドウを結合", "Merge All Windows", "合并所有窗口", "모든 윈도우 병합"),
            native: #selector(NSWindow.mergeAllWindows(_:)))
        add(window, "tab.reopen", "t", CommandNames.title("tab.reopen"), [.command, .shift])
        add(window, "tab.pin", "", CommandNames.title("tab.pin"))
        shortcuts.install(root)
        NSApp.mainMenu = root
        NSApp.windowsMenu = window
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        guard let id = item.identifier?.rawValue else { return true }
        if ["new", "document", "window", "open", "folder", "settings"].contains(id) { return true }
        guard let editor = NSApp.mainWindow?.windowController as? Editor else { return false }
        let doc = editor.target(for: id).doc
        if id.hasPrefix("markdown.") {
            if id == "markdown.auto" { item.state = editor.manualPreview ? .off : .on }
            return doc.format == .markdown
        }
        if id.hasPrefix("table.") {
            if id == "table.simple" { item.state = editor.simple ? .on : .off }
            if id == "table.header" { item.state = editor.header > 0 ? .on : .off }
            return doc.format.table
        }
        if id.hasPrefix("json.") { return doc.format.tree }
        if id.hasPrefix("macro.user.") || id == "macro.untilEnd" { return !editor.recording && !doc.streamed }
        if id == "stream" { return doc.streamed && !doc.state.flag("complete") }
        if id == "tab.pin" { item.state = editor.pinned ? .on : .off }
        if id == "seere.selection" { return editor.current.selectedRange().length > 0 }
        if id == "file.reveal" || id == "file.copyPath" { return doc.url != nil }
        if id == "tab.reopen" { return !recentlyClosed.isEmpty }
        if id.hasPrefix("format.") {
            item.state = id == "format." + doc.format.rawValue ? .on : .off
            return !doc.streamed || ["format.text", "format.csv", "format.tsv"].contains(id)
        }
        if id.hasPrefix("layout.") {
            item.state = id == "layout.\(editor.layout)" ? .on : .off
            return doc.format != .text || id != "layout.2"
        }
        if id.hasPrefix("md.") || id == "pasteTable" { return doc.format == .markdown }
        switch id {
        case "undo", "redo": return doc.state.flag(id)
        case "pretty", "compact": return doc.format.tree
        case "wrap", "lineNumbers", "invisibles": item.state = Prefs.bool(id) ? .on : .off
        case "record":
            item.state = editor.recording ? .on : .off
            return !doc.streamed
        case "play": return !editor.recording && (!editor.steps.isEmpty || !library.isEmpty)
        default: break
        }
        return true
    }

    @objc private func trigger(_ item: NSMenuItem) { run(item.identifier!.rawValue, in: active) }

    func run(_ id: String, in editor: Editor?) {
        switch id {
        case "new", "document", "window":
            newDocument(separate: id == "window")
            return
        case "open", "folder":
            choose(folder: id == "folder")
            return
        case "settings":
            showSettings()
            return
        default: break
        }
        guard let e = editor?.target(for: id) else { return }
        switch id {
        case "palette":
            if let command = Palette().choose() { run(command, in: e) }
        case "copy": e.current.copy(nil)
        case "cut": e.current.cut(nil)
        case "paste": e.current.paste(nil)
        case "all": e.current.selectAll(nil)
        case "close": e.window?.performClose(nil)
        case "nextTab": e.window?.selectNextTab(nil)
        case "prevTab": e.window?.selectPreviousTab(nil)
        case "sidebar":
            if e.folder != nil {
                e.showFolder(nil)
            } else if let parent = e.doc.url?.deletingLastPathComponent() {
                e.showFolder(parent)
            } else {
                choose(folder: true)
            }
        case "save", "saveAs", "utf8": e.save(as: id != "save", utf8: id == "utf8")
        case "undo", "redo": e.perform(id)
        case "find", "replace", "grep": search.present(e, id)
        case "next", "previous":
            if search.pattern.stringValue.isEmpty {
                search.present(e, "find")
            } else {
                search.move(id == "next" ? 1 : -1, in: e)
            }
        case "line":
            if let input = prompt(L("行番号", "Line number", "行号", "줄 번호")), let number = Int(input), number > 0 {
                if e.layout == 2 { e.setLayout(1) }
                e.perform("line", ["row": number])
            }
        case "wrap", "lineNumbers", "invisibles":
            Prefs.values[id] = !Prefs.bool(id)
            do {
                try Prefs.save()
                settingsChanged(id)
            } catch { report(error) }
        case "pretty", "compact": e.perform("format", ["flag": id == "pretty", "count": Prefs.number("indent")])
        case "pasteTable": e.pasteAsTable()
        case "record": e.toggleRecording()
        case "play", "macro.untilEnd": e.play(toEnd: id == "macro.untilEnd")
        case "macro.toggle": macros.present(e)
        case "seere.open", "seere.selection": seere.send(e, selection: id == "seere.selection")
        case "app.keyboard": shortcuts.showWindow(nil)
        case "view.display": showSettings()
        case "stream": e.toggleLoading()
        case "tab.reopen":
            if let (path, view) = recentlyClosed.popLast() {
                if let existing = editors.first(where: { $0.doc.url == path }) {
                    existing.window?.makeKeyAndOrderFront(nil)
                } else {
                    do { add(Document(try Core.call("open", ["path": path.path])), view: view) } catch {
                        open([path])
                    }
                }
            }
        case "tab.pin": e.togglePin()
        case "view.compare": e.chooseComparison()
        case "view.window": add(e.doc, separate: true, view: e.snapshot)
        case "view.splitRight", "view.splitBelow", "view.focusOther", "view.single": e.splitCommand(id)
        case "view.ruler", "view.guide", "view.toolbar":
            let key = String(id.dropFirst(5))
            if key == "guide" {
                Prefs.values[key] = Prefs.number(key) > 0 ? 0 : 80
            } else {
                Prefs.values[key] = !Prefs.bool(key)
            }
            do {
                try Prefs.save()
                settingsChanged(key)
            } catch { report(error) }
        case "session.recovery": recoveryPanel()
        case "file.copyPath": if let path = e.doc.url?.path { copyText(path) }
        case "file.reveal":
            if let url = e.doc.url {
                e.showFolder(url.deletingLastPathComponent())
                e.sidebar.reveal(url)
            }
        case "folder.refresh": e.sidebar.refresh()
        case "file.actions": e.sidebar.actions(e.doc.url ?? e.folder)
        case "table.simple":
            e.simple.toggle()
            e.inspector.refresh()
            changed()
        case "table.header":
            e.header = e.header > 0 ? 0 : 1
            e.inspector.refresh()
            changed()
        case "table.source", "markdown.source", "json.source":
            e.inlinePreview = false
            e.setLayout(0)
        case "table.split", "markdown.split", "json.split":
            e.inlinePreview = false
            e.setLayout(1)
        case "table.table", "markdown.preview", "json.tree": e.setLayout(2)
        case "markdown.image": e.perform("markup", ["action": "image"])
        case "markdown.inline": e.toggleInline()
        case "markdown.outline": e.inspector.outline()
        case "markdown.refresh", "markdown.auto":
            e.manualPreview = id == "markdown.refresh"
            if e.layout == 0 { e.setLayout(1) } else { e.inspector.refresh() }
        case "json.copyPath", "json.edit", "json.issue", "json.nextIssue", "json.expand":
            e.inspector.jsonCommand(id)
        default:
            if id.hasPrefix("macro.user.") { e.play(id) }
            if id.hasPrefix("markdown.copy") {
                do {
                    let data = try e.doc.call(
                        "copyTable",
                        [
                            "mode": id.contains("Csv") ? "csv" : "tsv", "flag": id.hasSuffix("Source"),
                            "start": e.selectionBytes.int("start"),
                        ])
                    copyText(data.string("text"))
                } catch { report(error) }
            }
            if id.hasPrefix("edit.") { e.navigate(id) }
            if id.hasPrefix("md.") {
                e.perform("markup", ["action": String(id.dropFirst(3)), "flag": e.doc.newline == "\r\n"])
            }
            if id.hasPrefix("layout."), let index = Int(id.suffix(1)) { e.setLayout(index) }
            if id.hasPrefix("format."), let f = Format(rawValue: String(id.dropFirst(7))) { e.setFormat(f) }
        }
    }
}
