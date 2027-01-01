import AppKit

extension Source {
    func drawMarks(in rect: NSRect) {
        guard Prefs.bool("invisibles"), let layout = layoutManager, let container = textContainer else { return }
        let text = string as NSString
        let origin = textContainerOrigin
        let visible = rect.offsetBy(dx: -origin.x, dy: -origin.y)
        let glyphs = layout.glyphRange(forBoundingRect: visible, in: container)
        let range = layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedSystemFont(ofSize: min(11, Prefs.font.pointSize * 0.75), weight: .regular),
            .foregroundColor: NSColor.secondaryLabelColor,
        ]
        func mark(_ label: String, _ name: String, _ index: Int) {
            guard Prefs.bool("mark." + name) else { return }
            var point = NSPoint.zero
            if index < text.length {
                let glyph = layout.glyphIndexForCharacter(at: index)
                guard glyph < layout.numberOfGlyphs else { return }
                point = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).origin
                point.x += layout.location(forGlyphAt: glyph).x
            } else if layout.extraLineFragmentTextContainer != nil {
                point = layout.extraLineFragmentRect.origin
                point.x += container.lineFragmentPadding
            } else if layout.numberOfGlyphs > 0 {
                let last = layout.lineFragmentUsedRect(forGlyphAt: layout.numberOfGlyphs - 1, effectiveRange: nil)
                point = NSPoint(x: last.maxX, y: last.minY)
            }
            label.draw(at: NSPoint(x: origin.x + point.x, y: origin.y + point.y + 2), withAttributes: attributes)
        }
        for i in range.location..<NSMaxRange(range) {
            switch text.character(at: i) {
            case 32: mark("·", "space", i)
            case 0x3000: mark("□", "wide_space", i)
            case 9: mark("→", "tab", i)
            case 13:
                if i + 1 < text.length && text.character(at: i + 1) == 10 {
                    mark("CRLF", "crlf", i)
                } else {
                    mark("CR", "cr", i)
                }
            case 10: if i == 0 || text.character(at: i - 1) != 13 { mark("LF", "lf", i) }
            default: break
            }
        }
        if NSMaxRange(range) == text.length, let doc = (delegate as? Editor)?.doc,
            doc.state.flag("complete"), doc.state.int("end") == doc.state.int("bytes")
        {
            mark("∎", "end", text.length)
        }
    }
}

// Sample the insertion points along the caret's visual line. TextKit positions
// the ticks and the shared metrics index supplies the encoded byte counts.
final class ColumnRuler: NSRulerView {
    override init(scrollView: NSScrollView?, orientation: NSRulerView.Orientation) {
        super.init(scrollView: scrollView, orientation: orientation)
        clientView = scrollView?.documentView
        reservedThicknessForMarkers = 0
        ruleThickness = 20
    }
    required init(coder: NSCoder) { fatalError() }
    override func drawHashMarksAndLabels(in rect: NSRect) {
        guard let view = clientView as? Source, let editor = view.delegate as? Editor,
            let manager = view.layoutManager, let container = view.textContainer,
            !editor.doc.closed, !view.hasMarkedText()
        else { return }
        let caret = view.selectedRange().location
        let origin = view.textContainerOrigin
        var y = manager.extraLineFragmentRect.midY
        if caret < view.string.utf16.count || (caret > 0 && manager.extraLineFragmentTextContainer == nil) {
            let glyph = manager.glyphIndexForCharacter(at: min(caret, view.string.utf16.count - 1))
            guard glyph < manager.numberOfGlyphs else { return }
            y = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).midY
        }
        let width = max(1, (" " as NSString).size(withAttributes: [.font: Prefs.font]).width)
        let left = origin.x + container.lineFragmentPadding
        let first = max(0, Int((view.visibleRect.minX - left) / width / 10))
        let last = first + min(510, Int(view.visibleRect.width / width / 10) + 1)
        var positions = [Int]()
        var points = [CGFloat]()
        for i in first...last {
            let x = left + CGFloat(i * 10) * width
            let index = view.characterIndexForInsertion(at: NSPoint(x: x, y: y + origin.y))
            let byte = view.string.byteOffset(index)
            if positions.last == byte { continue }
            positions.append(byte)
            points.append(convert(NSPoint(x: x, y: 0), from: view).x)
        }
        let start = view.string.byteOffset(caret)
        let args: Fields = [
            "action": "ruler", "data": positions, "start": start, "end": start, "count": Prefs.number("tab_width"),
            "flag": Prefs.string("rulerMode") == "byte",
        ]
        guard let labels = (try? editor.doc.call("metrics", args))?["labels"] as? [Any] else { return }
        for (i, label) in labels.enumerated() {
            guard let value = label as? Int else { continue }
            let x = points[i]
            NSColor.separatorColor.setFill()
            NSRect(x: x, y: 0, width: 1, height: ruleThickness).fill()
            String(value).draw(
                at: NSPoint(x: x + 4, y: 3),
                withAttributes: [
                    .font: NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .regular),
                    .foregroundColor: NSColor.secondaryLabelColor,
                ])
        }
    }
}
