import AppKit

@MainActor
func L(_ ja: String, _ en: String, _ zh: String, _ ko: String) -> String {
    switch Prefs.language {
    case "ja": return ja
    case "zh-CN": return zh
    case "ko": return ko
    default: return en
    }
}

@MainActor
enum Prefs {
    static var root: URL? = {
        if let path = ProcessInfo.processInfo.environment["NISABA_STATE_DIR"] {
            return path.isEmpty ? nil : URL(fileURLWithPath: path, isDirectory: true)
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
            .appendingPathComponent("nisaba-dev", isDirectory: true)
    }()
    static let defaults: Fields = [
        "language": "system", "tone": "system", "neutral": true, "font_size": 14, "font": "",
        "wrap": false, "tab_width": 4, "indent": 2, "header": false, "crlf": false, "mode": "text",
        "encoding": "UTF-8", "session": true, "preview_ms": 120, "invisibles": false,
        "history": true, "recursive": true, "case": false, "word": false, "seere_path": "", "seere_button": true,
        "mark.space": true, "mark.wide_space": true, "mark.tab": true, "mark.cr": true, "mark.lf": true,
        "mark.crlf": true, "mark.end": true,
        "ruler": false, "margin": "number", "rulerMode": "column", "guide": 0, "window": true, "character": true,
        "lineNumbers": true, "toolbar": true, "spell": false, "checkpoint_seconds": 2,
    ]
    static var values = defaults
    static let encodings = ["UTF-8", "UTF-8 BOM", "UTF-16LE", "UTF-16BE", "CP932", "EUC-JP"]
    static func string(_ key: String) -> String { values.string(key) }
    static func number(_ key: String) -> Int { values.int(key) }
    static func bool(_ key: String) -> Bool { values.flag(key) }
    static var language: String {
        let choice = string("language")
        if choice != "system" { return choice }
        let lang = Locale.preferredLanguages.first ?? "en"
        if lang.hasPrefix("zh-Hans") || lang.hasPrefix("zh-CN") { return "zh-CN" }
        return String(lang.prefix(2))
    }
    static var font: NSFont {
        let size = CGFloat(min(32, max(10, number("font_size"))))
        return NSFont(name: string("font"), size: size)
            ?? NSFont.monospacedSystemFont(ofSize: size, weight: .regular)
    }
    static func load() throws {
        if let root {
            try FileManager.default.createDirectory(
                at: root, withIntermediateDirectories: true,
                attributes: [.posixPermissions: 0o700])
            let file = root.appendingPathComponent("swift-settings.json")
            if FileManager.default.fileExists(atPath: file.path) {
                values.merge(try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? Fields ?? [:]) {
                    _, v in v
                }
            } else if let data = try? Data(contentsOf: root.appendingPathComponent("display.json")),
                let old = try JSONSerialization.jsonObject(with: data) as? Fields
            {
                var options = old["options"] as? Fields ?? [:]
                options["mode"] = options.string("mode").isEmpty ? "text" : options.string("mode").lowercased()
                let names = [
                    "utf8": "UTF-8", "utf8_bom": "UTF-8 BOM", "utf16_le": "UTF-16LE",
                    "utf16_be": "UTF-16BE", "cp932": "CP932", "euc_jp": "EUC-JP",
                ]
                options["encoding"] = names[options.string("encoding")] ?? "UTF-8"
                for key in defaults.keys where options[key] != nil { values[key] = options[key] }
                values["lineNumbers"] = old.string("margin") != "off"
                values["invisibles"] = old.flag("visible")
                if let markers = old["marks"] as? [String] {
                    for key in defaults.keys where key.hasPrefix("mark.") {
                        values[key] = markers.contains(String(key.dropFirst(5)))
                    }
                }
                if ["chars", "bytes", "number"].contains(old.string("margin")) {
                    values["margin"] = old.string("margin")
                }
                if ["column", "byte"].contains(old.string("ruler")) {
                    values["ruler"] = true
                    values["rulerMode"] = old.string("ruler")
                }
                values["guide"] = old.int("guide")
            }
        }
        apply()
    }
    static func save() throws {
        if let root {
            try JSONSerialization.data(withJSONObject: values, options: [.prettyPrinted, .sortedKeys])
                .write(to: root.appendingPathComponent("swift-settings.json"), options: .atomic)
        }
        apply()
    }
    static func apply() {
        _ = try? Core.call("language", ["text": language])
        switch string("tone") {
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        default: NSApp.appearance = nil
        }
    }
}

@MainActor
final class Settings: NSWindowController {
    private(set) var choices: [String: [Any]] = [:]
    private let tabs = NSTabView()
    private var page = NSStackView()

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 478),
            styleMask: [.titled, .closable], backing: .buffered, defer: false)
        super.init(window: win)
        win.isReleasedWhenClosed = false
        win.tabbingMode = .disallowed
        win.center()
        let box = NSStackView()
        box.orientation = .vertical
        box.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 16, right: 20)
        box.spacing = 12
        let search = NSSearchField()
        search.placeholderString = L(
            "設定名・IDで検索", "Search settings by name or ID", "按名称或 ID 搜索设置", "설정 이름 또는 ID 검색")
        search.delegate = self
        box.addArrangedSubview(search)
        box.addArrangedSubview(tabs)
        box.addArrangedSubview(
            NSStackView(views: [
                NSButton(
                    title: L("再読み込み", "Reload", "重新加载", "다시 읽기"), target: self, action: #selector(reloadFile)),
                NSButton(
                    title: L("表示を初期化", "Reset Display", "重置显示", "표시 재설정"), target: self,
                    action: #selector(resetDisplay)),
                NSButton(
                    title: L("すべて初期化…", "Reset All…", "全部重置…", "모두 재설정…"), target: self,
                    action: #selector(resetAll)),
            ]))
        win.contentView = box
        reload()
    }
    required init?(coder: NSCoder) { fatalError() }

    private func section(_ name: String) {
        let tab = NSTabViewItem(identifier: name)
        tab.label = name
        page = NSStackView()
        page.orientation = .vertical
        page.alignment = .leading
        page.spacing = 13
        page.edgeInsets = NSEdgeInsets(top: 20, left: 24, bottom: 20, right: 24)
        tab.view = page
        tabs.addTabViewItem(tab)
    }
    private func row(_ name: String, _ key: String, _ options: [Any]? = nil, _ labels: [String]? = nil) {
        let control: NSControl
        if let options {
            choices[key] = options
            let pop = NSPopUpButton()
            pop.addItems(withTitles: labels ?? options.map { String(describing: $0) })
            pop.selectItem(at: options.firstIndex { "\($0)" == "\(Prefs.values[key]!)" } ?? 0)
            control = pop
        } else {
            let button = NSButton(checkboxWithTitle: "", target: nil, action: nil)
            button.state = Prefs.bool(key) ? .on : .off
            control = button
        }
        control.identifier = NSUserInterfaceItemIdentifier(key)
        control.target = self
        control.action = #selector(changed(_:))
        control.setAccessibilityLabel(name)
        let label = NSTextField(labelWithString: name)
        label.alignment = .right
        label.widthAnchor.constraint(equalToConstant: 185).isActive = true
        let reset = NSButton(
            image: NSImage(
                systemSymbolName: "arrow.counterclockwise",
                accessibilityDescription: L("初期化", "Reset", "重置", "재설정"))!, target: self,
            action: #selector(resetOne(_:)))
        reset.identifier = control.identifier
        reset.isBordered = false
        let line = NSStackView(views: [label, control, reset])
        line.toolTip = name + " " + key
        line.spacing = 14
        control.widthAnchor.constraint(lessThanOrEqualToConstant: 225).isActive = true
        page.addArrangedSubview(line)
    }
    func reload() {
        let index = tabs.selectedTabViewItem.map { tabs.indexOfTabViewItem($0) } ?? 0
        tabs.tabViewItems.forEach(tabs.removeTabViewItem)
        window?.title = L("設定", "Settings", "设置", "설정")
        section(L("一般", "General", "通用", "일반"))
        let system = L("システムに合わせる", "System", "跟随系统", "시스템")
        row(
            L("表示言語", "Language", "显示语言", "표시 언어"), "language", ["system", "ja", "en", "zh-CN", "ko"],
            [system, "日本語", "English", "简体中文", "한국어"])
        row(
            L("外観", "Appearance", "外观", "외관"), "tone", ["system", "light", "dark"],
            [system, L("ライト", "Light", "浅色", "라이트"), L("ダーク", "Dark", "深色", "다크")])
        row(L("標準のツールバー", "Show toolbar", "显示工具栏", "도구 막대 표시"), "toolbar")
        row(L("ニュートラル配色", "Neutral colors", "中性色", "무채색"), "neutral")
        row(L("セッションを復元", "Restore session", "恢复会话", "세션 복원"), "session")
        row(
            L("復旧記録の間隔（秒）", "Backup interval (s)", "备份间隔（秒）", "백업 간격(초)"), "checkpoint_seconds",
            [1, 2, 5, 10, 15])
        let note = NSTextField(
            wrappingLabelWithString: L(
                "復元を有効にすると、未保存の内容とファイルの場所をこのMacに平文で保存します。",
                "Recovery stores unsaved text and paths on this Mac in plain text.", "恢复功能在本机以明文保存未保存的内容和路径。",
                "복구 기능은 이 Mac에 미저장 내용과 경로를 일반 텍스트로 저장합니다."))
        note.textColor = .secondaryLabelColor
        note.font = .systemFont(ofSize: 12)
        note.preferredMaxLayoutWidth = 394
        page.addArrangedSubview(note)
        section(L("エディタ", "Editor", "编辑器", "편집기"))
        let fonts = NSFontManager.shared.availableFontNames(with: .fixedPitchFontMask) ?? []
        row(L("フォント", "Font", "字体", "서체"), "font", [""] + fonts, [system] + fonts)
        row(L("文字サイズ", "Font size", "字号", "글자 크기"), "font_size", Array(10...32))
        row(L("タブ幅", "Tab width", "制表宽度", "탭 너비"), "tab_width", [2, 4, 8])
        row(L("行番号", "Line numbers", "行号", "줄 번호"), "lineNumbers")
        row(L("行を折り返す", "Wrap lines", "自动换行", "자동 줄바꿈"), "wrap")
        row(L("空白記号を表示", "Show invisibles", "显示不可见字符", "공백 문자 표시"), "invisibles")
        row(L("スペルチェック", "Check spelling", "拼写检查", "맞춤법 검사"), "spell")
        section(L("書類", "Documents", "文档", "문서"))
        row(
            L("新規書類の形式", "New document format", "新文档格式", "새 문서 형식"), "mode", Format.allCases.map(\.rawValue),
            Format.allCases.map(\.title))
        row(L("文字コード", "Default encoding", "默认编码", "기본 인코딩"), "encoding", Prefs.encodings)
        row(L("新規書類でCRLFを使用", "Use CRLF in new files", "新文件使用 CRLF", "새 파일에 CRLF 사용"), "crlf")
        row(L("先頭行を見出しにする", "First row as header", "首行作为标题", "첫 행을 머리글로"), "header")
        row(L("JSONの字下げ", "JSON indentation", "JSON 缩进", "JSON 들여쓰기"), "indent", [2, 4, 8])
        row(
            L("プレビュー待ち時間（ms）", "Preview delay (ms)", "预览延迟（ms）", "미리 보기 대기(ms)"), "preview_ms",
            [0, 120, 300, 600, 1000])
        section(L("検索", "Search", "搜索", "검색"))
        row(L("検索履歴", "Search history", "搜索历史", "검색 기록"), "history")
        row(L("大文字と小文字を区別", "Match case", "区分大小写", "대소문자 구분"), "case")
        row(L("単語単位", "Whole words", "全字匹配", "단어 단위"), "word")
        row(L("サブフォルダを含む", "Include subfolders", "包含子文件夹", "하위 폴더 포함"), "recursive")
        page.addArrangedSubview(
            NSButton(title: CommandNames.title("app.keyboard") + "…", target: self, action: #selector(showKeys)))
        section(L("表示", "Display", "显示", "표시"))
        row(
            L("行番号の横に表示", "Line margin", "行边距", "행 여백"), "margin", ["number", "chars", "bytes"],
            [
                L("行番号のみ", "Numbers only", "仅行号", "줄 번호만"), L("文字数", "Characters", "字符数", "글자 수"),
                L("バイト数", "Bytes", "字节数", "바이트 수"),
            ])
        row(
            L("列の単位", "Column units", "列单位", "열 단위"), "rulerMode", ["column", "byte"],
            [L("文字幅", "Display columns", "显示列", "표시 열"), L("バイト", "Bytes", "字节", "바이트")])
        row(L("ルーラー", "Ruler", "标尺", "눈금자"), "ruler")
        row(L("桁ガイド", "Column guide", "列参考线", "열 안내선"), "guide", [0, 40, 80, 120])
        row(L("文字数を表示", "Character count", "字符数", "글자 수"), "character")
        row(L("ウィンドウ位置を復元", "Restore windows", "恢复窗口", "윈도우 복원"), "window")
        page.addArrangedSubview(
            NSStackView(views: [
                NSButton(
                    title: L("設定を読み込む…", "Import Settings…", "导入设置…", "설정 가져오기…"), target: self,
                    action: #selector(importSettings)),
                NSButton(
                    title: L("設定を書き出す…", "Export Settings…", "导出设置…", "설정 내보내기…"), target: self,
                    action: #selector(exportSettings)),
            ]))
        section(L("空白記号", "Whitespace", "空白符", "공백"))
        row(L("半角スペース", "Space", "空格", "공백"), "mark.space")
        row(L("全角スペース", "Wide space", "全角空格", "전각 공백"), "mark.wide_space")
        row(L("タブ", "Tab", "制表符", "탭"), "mark.tab")
        row("CR", "mark.cr")
        row("LF", "mark.lf")
        row("CRLF", "mark.crlf")
        row(L("文末", "End of file", "文末", "파일 끝"), "mark.end")
        section("seere")
        row(L("ツールバーに表示", "Show in toolbar", "在工具栏显示", "도구 막대 표시"), "seere_button")
        let path = NSTextField(
            labelWithString: Prefs.string("seere_path").isEmpty
                ? L("自動検出", "Automatic", "自动检测", "자동 감지") : Prefs.string("seere_path"))
        path.lineBreakMode = .byTruncatingMiddle
        path.widthAnchor.constraint(equalToConstant: 360).isActive = true
        page.addArrangedSubview(path)
        page.addArrangedSubview(
            NSStackView(views: [
                NSButton(
                    title: L("seereを選択…", "Choose seere…", "选择 seere…", "seere 선택…"), target: self,
                    action: #selector(pickSeere)),
                NSButton(
                    title: L("自動検出", "Automatic", "自动检测", "자동 감지"), target: self, action: #selector(resetSeere)),
            ]))
        tabs.selectTabViewItem(at: (0..<tabs.numberOfTabViewItems).contains(index) ? index : 0)
    }

    @objc private func changed(_ sender: NSControl) {
        guard let key = sender.identifier?.rawValue else { return }
        let old = Prefs.values
        if let pop = sender as? NSPopUpButton {
            guard let options = choices[key], options.indices.contains(pop.indexOfSelectedItem) else { return }
            Prefs.values[key] = options[pop.indexOfSelectedItem]
        } else {
            Prefs.values[key] = (sender as? NSButton)?.state == .on
        }
        do {
            try Prefs.save()
            App.current.settingsChanged(key)
            if key == "language" { reload() }
        } catch {
            Prefs.values = old
            reload()
            App.current.report(error)
        }
    }
}

extension Settings: NSSearchFieldDelegate {
    func controlTextDidChange(_ obj: Notification) {
        guard let query = (obj.object as? NSSearchField)?.stringValue else { return }
        var first: NSTabViewItem?
        for tab in tabs.tabViewItems {
            for view in tab.view?.subviews ?? [] {
                view.isHidden =
                    !query.isEmpty && !(tab.label + " " + (view.toolTip ?? "")).localizedStandardContains(query)
                if !view.isHidden && first == nil { first = tab }
            }
        }
        if let first, !query.isEmpty { tabs.selectTabViewItem(first) }
    }
    @objc private func reloadFile() {
        let old = Prefs.values
        do {
            Prefs.values = Prefs.defaults
            try Prefs.load()
            reload()
            for key in ["language", "header", "session"] { App.current.settingsChanged(key) }
        } catch {
            Prefs.values = old
            App.current.report(error)
        }
    }
    private func reset(_ keys: [String]) {
        let old = Prefs.values
        for key in keys { Prefs.values[key] = Prefs.defaults[key] }
        do {
            try Prefs.save()
            reload()
            if keys.count == 1 {
                App.current.settingsChanged(keys[0])
            } else {
                for key in ["language", "header", "session"] { App.current.settingsChanged(key) }
            }
        } catch {
            Prefs.values = old
            App.current.report(error)
        }
    }
    @objc private func resetOne(_ sender: NSButton) { if let id = sender.identifier?.rawValue { reset([id]) } }
    @objc private func resetDisplay() {
        reset(
            Prefs.defaults.keys.filter {
                $0.hasPrefix("mark.")
                    || ["margin", "rulerMode", "lineNumbers", "ruler", "invisibles", "guide"].contains($0)
            })
    }
    @objc private func resetAll() {
        let alert = NSAlert()
        alert.messageText = L("設定を初期化しますか？", "Reset all settings?", "重置所有设置？", "설정을 재설정할까요?")
        alert.showsSuppressionButton = true
        alert.suppressionButton?.title = Settings.includeShortcuts
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: L("キャンセル", "Cancel", "取消", "취소"))
        if alert.runModal() == .alertFirstButtonReturn {
            if alert.suppressionButton?.state == .on {
                do { try App.current.shortcuts.change("resetAll") } catch {
                    App.current.report(error)
                    return
                }
            }
            reset(Array(Prefs.defaults.keys))
        }
    }
    static var includeShortcuts: String { L("ショートカットを含める", "Include shortcuts", "包含快捷键", "단축키 포함") }
}
