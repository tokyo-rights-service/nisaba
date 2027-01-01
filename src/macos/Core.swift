import AppKit

typealias Fields = [String: Any]

extension Dictionary where Key == String, Value == Any {
    func int(_ key: String) -> Int { self[key] as? Int ?? 0 }
    func flag(_ key: String) -> Bool { self[key] as? Bool ?? false }
    func string(_ key: String) -> String { self[key] as? String ?? "" }
}

struct Failure: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

@MainActor
enum Core {
    static func call(_ op: String, _ args: Fields = [:]) throws -> Fields {
        var request = args
        request["op"] = op
        let data = try JSONSerialization.data(withJSONObject: request)
        let result = String(decoding: data, as: UTF8.self).withCString { nisaba_request($0)! }
        defer { nisaba_free(result) }
        let bytes = Data(bytesNoCopy: result, count: strlen(result), deallocator: .none)
        guard let response = try JSONSerialization.jsonObject(with: bytes) as? Fields else {
            throw Failure("Invalid document response")
        }
        if let error = response["error"] as? String { throw Failure(error) }
        return response
    }
}

extension String {
    // AppKit selections use UTF-16. Rust indexes the original UTF-8 bytes.
    func byteOffset(_ offset: Int) -> Int {
        let u = utf16
        guard offset >= 0, var i = u.index(u.startIndex, offsetBy: offset, limitedBy: u.endIndex) else {
            return utf8.count
        }
        if i.samePosition(in: utf8) == nil { i = u.index(before: i) }
        return utf8.distance(from: utf8.startIndex, to: i)
    }

    func utf16Offset(_ offset: Int) -> Int {
        let u = utf8
        guard offset >= 0, var i = u.index(u.startIndex, offsetBy: offset, limitedBy: u.endIndex) else {
            return utf16.count
        }
        while i.samePosition(in: utf16) == nil { i = u.index(before: i) }
        return utf16.distance(from: utf16.startIndex, to: i)
    }

    func range(bytes start: Int, _ end: Int) -> NSRange {
        let i = utf16Offset(start)
        return NSRange(location: i, length: max(0, utf16Offset(end) - i))
    }
}

enum Format: String, CaseIterable {
    case text, csv, tsv, markdown, json, jsonc, jsonl, ndjson
    var table: Bool { self == .csv || self == .tsv }
    var tree: Bool { !table && self != .text && self != .markdown }
    @MainActor var title: String {
        switch self {
        case .text: return L("テキスト", "Text", "文本", "텍스트")
        case .markdown: return "Markdown"
        default: return rawValue.uppercased()
        }
    }
    @MainActor var paneTitle: String {
        if table { return L("表", "Table", "表格", "표") }
        if tree { return L("ツリー", "Tree", "树", "트리") }
        return L("プレビュー", "Preview", "预览", "미리 보기")
    }
}

@MainActor
final class Document {
    let id: Int
    private(set) var state: Fields
    private(set) var text: String
    var url: URL? { (state["path"] as? String).map { URL(fileURLWithPath: $0) } }
    var dirty: Bool { state.flag("dirty") }
    var streamed: Bool { state["stream"] is [Int] }
    var revision: Int { state.int("revision") }
    var separator: String { format == .csv ? "," : "\t" }
    var format: Format
    var newline: String
    var closed = false

    private var simple = false
    init(viewOf other: Document) {
        state = other.state
        text = other.text
        id = other.id
        format = other.format
        newline = other.newline
    }
    init(_ data: Fields) {
        state = data
        text = data.string("text")
        id = data.int("id")
        let ext = (data.string("path") as NSString).pathExtension.lowercased()
        let inferred = ext == "txt" || ext.isEmpty ? data.string("delimiter") : ext
        format = ext == "md" ? .markdown : Format(rawValue: inferred) ?? .text
        if data["stream"] is [Int] && !format.table { format = .text }
        newline = text.contains("\r\n") ? "\r\n" : (text.contains("\r") ? "\r" : "\n")
        if text.isEmpty && data.string("path").isEmpty {
            newline = Prefs.bool("crlf") ? "\r\n" : "\n"
            format = Format(rawValue: Prefs.string("mode")) ?? .text
        }
    }

    @discardableResult
    func call(_ op: String, _ fields: Fields = [:]) throws -> Fields {
        var args = fields
        if streamed { args["span"] = [state.int("start"), state.int("end")] }
        if op == "table" { simple = fields.flag("flag") }
        args["simple"] = fields["simple"] ?? simple
        args["id"] = id
        args["revision"] = revision
        if args["mode"] == nil { args["mode"] = format.rawValue }
        let result = try Core.call(op, args)
        if result["revision"] != nil {
            state = result
            if let source = result["text"] as? String { text = source }
        }
        return result
    }

    func close() {
        if !closed {
            _ = try? call("close")
            closed = true
        }
    }

    // Use the range reported by TextKit when available. IME composition and
    // multi-range replacements fall back to an exact byte diff on commit.
    func commit(_ next: String, hint: NSRange?) throws -> (Int, Int, String)? {
        let a = text.utf8
        let b = next.utf8
        var start = 0
        var oldEnd = a.count
        var newEnd = b.count
        if let hint, hint.location <= text.utf16.count, NSMaxRange(hint) <= text.utf16.count {
            start = text.byteOffset(hint.location)
            oldEnd = text.byteOffset(NSMaxRange(hint))
            newEnd = oldEnd + b.count - a.count
        }
        if newEnd < start || newEnd > b.count || !a.prefix(start).elementsEqual(b.prefix(start))
            || !a.suffix(a.count - oldEnd).elementsEqual(b.suffix(b.count - newEnd))
        {
            start = 0
            oldEnd = a.count
            newEnd = b.count
        }
        if start == 0 && oldEnd == a.count {
            for (x, y) in zip(a, b) {
                if x != y { break }
                start += 1
            }
            for (x, y) in zip(a.reversed(), b.reversed()) {
                if x != y || min(oldEnd, newEnd) <= start { break }
                oldEnd -= 1
                newEnd -= 1
            }
        }
        if start == oldEnd && start == newEnd { return nil }
        while start > 0 && start < b.count && b[b.index(b.startIndex, offsetBy: start)] & 0xc0 == 0x80 {
            start -= 1
        }
        while newEnd < b.count && b[b.index(b.startIndex, offsetBy: newEnd)] & 0xc0 == 0x80 {
            oldEnd += 1
            newEnd += 1
        }
        let value = String(decoding: b.dropFirst(start).prefix(newEnd - start), as: UTF8.self)
        try call("edit", ["start": start, "end": oldEnd, "text": value])
        text = next
        return (start, oldEnd, value)
    }
}
