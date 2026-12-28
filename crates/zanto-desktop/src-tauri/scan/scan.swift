// Reads and draws the pages of a scanned PDF with macOS's own text recognition. Nothing leaves
// the Mac. Called from `src/scan.rs`, which has checked the file first.
//
// Both functions get the file's bytes, never a path. The strings they return are freed with
// `zanto_scan_free`; nil: the page can't be opened.
import CoreGraphics
import Foundation
import ImageIO
import PDFKit
import Vision

/// More than an A4 page needs at the largest reading size.
private let maxPixels = 16_000_000.0

private struct Word {
    var a: CGPoint, b: CGPoint
    var h: Double
    var text: String
}

private func document(_ data: UnsafePointer<UInt8>, _ length: Int, _ password: UnsafePointer<CChar>?) -> PDFDocument? {
    guard let doc = PDFDocument(data: Data(bytes: data, count: length)) else { return nil }
    if doc.isLocked {
        guard let password, doc.unlock(withPassword: String(cString: password)) else { return nil }
    }
    return doc
}

/// The page as it is shown, in points.
private func size(_ page: PDFPage) -> CGSize? {
    let box = page.bounds(for: .mediaBox)
    let turned = page.rotation % 180 != 0
    let size = turned ? CGSize(width: box.height, height: box.width) : box.size
    return size.width >= 10 && size.height >= 10 && size.width <= 20000 && size.height <= 20000 ? size : nil
}

/// A grey picture of the page, `scale` pixels per point, turned by `turn` around its middle.
private func picture(_ page: PDFPage, _ points: CGSize, _ wanted: Double, _ turn: Double) -> CGImage? {
    let scale = min(wanted, (maxPixels / (points.width * points.height)).squareRoot())
    let (w, h) = (Int(points.width * scale), Int(points.height * scale))
    guard w > 0, h > 0,
          let c = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w,
                            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
    else { return nil }
    c.setFillColor(gray: 1, alpha: 1)
    c.fill(CGRect(x: 0, y: 0, width: w, height: h))
    c.interpolationQuality = .high
    c.translateBy(x: Double(w) / 2, y: Double(h) / 2)
    c.rotate(by: turn)
    c.scaleBy(x: scale, y: scale)
    c.translateBy(x: -points.width / 2, y: -points.height / 2)
    page.draw(with: .mediaBox, to: c)
    return c.makeImage()
}

/// The words, in points from the top left, and the middle of each line.
private func recognise(_ image: CGImage, _ points: CGSize) -> ([Word], [CGPoint])? {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    // It "corrects" amounts and names.
    request.usesLanguageCorrection = false
    request.recognitionLanguages = ["en-US"]
    request.minimumTextHeight = 0
    do { try VNImageRequestHandler(cgImage: image).perform([request]) } catch { return nil }
    func point(_ q: CGPoint) -> CGPoint { CGPoint(x: q.x * points.width, y: (1 - q.y) * points.height) }
    var words: [Word] = []
    var middles: [CGPoint] = []
    for found in request.results ?? [] {
        guard let line = found.topCandidates(1).first else { continue }
        let (a, b) = (point(found.topLeft), point(found.bottomRight))
        middles.append(CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2))
        for part in line.string.split(whereSeparator: \.isWhitespace) {
            guard let q = try? line.boundingBox(for: part.startIndex..<part.endIndex) else { continue }
            let (tl, tr, bl, br) = (point(q.topLeft), point(q.topRight), point(q.bottomLeft), point(q.bottomRight))
            words.append(Word(a: CGPoint(x: (tl.x + bl.x) / 2, y: (tl.y + bl.y) / 2),
                              b: CGPoint(x: (tr.x + br.x) / 2, y: (tr.y + br.y) / 2),
                              h: hypot(tl.x - bl.x, tl.y - bl.y), text: String(part)))
        }
    }
    return (words, middles)
}

/// The turn at which the middles of the lines fall on the fewest rows.
private func tilt(_ middles: [CGPoint], _ points: CGSize) -> Double {
    func score(_ t: Double) -> Double {
        var bins: [Int: Double] = [:]
        for v in middles {
            // Around the middle of the page, like the picture is turned.
            let y = (v.y - points.height / 2) - (v.x - points.width / 2) * tan(t)
            for k in 0..<3 { bins[Int(((y + Double(k) * 0.4) / 1.2).rounded(.down)) * 3 + k, default: 0] += 1 }
        }
        return bins.values.reduce(0) { $0 + $1 * $1 }
    }
    let all = stride(from: -3.0, through: 3.0, by: 0.05).map { $0 * .pi / 180 }
    let scores = all.map(score)
    let best = scores.max() ?? 0
    let good = zip(all, scores).filter { $0.1 >= best * 0.98 }.map { $0.0 }
    return good.reduce(0, +) / Double(max(good.count, 1))
}

private func text(_ s: String) -> UnsafeMutablePointer<CChar>? { strdup(s) }

@_cdecl("zanto_scan_free")
public func zantoScanFree(_ s: UnsafeMutablePointer<CChar>?) { free(s) }

@_cdecl("zanto_scan_pages")
public func zantoScanPages(_ data: UnsafePointer<UInt8>, _ length: Int, _ password: UnsafePointer<CChar>?) -> Int32 {
    autoreleasepool {
        document(data, length, password).map { Int32(clamping: $0.pageCount) } ?? -1
    }
}

/// Page `page` (from 0), read at each of `zooms` times 300 dpi. A first line "turn<TAB>radians",
/// then per word "reading<TAB>y<TAB>x0<TAB>x1<TAB>height<TAB>text", all in points of the
/// straightened page.
@_cdecl("zanto_scan_read")
public func zantoScanRead(_ data: UnsafePointer<UInt8>, _ length: Int, _ password: UnsafePointer<CChar>?, _ page: Int32,
                          _ zooms: UnsafePointer<Double>, _ count: Int) -> UnsafeMutablePointer<CChar>? {
    autoreleasepool { () -> UnsafeMutablePointer<CChar>? in
        guard let doc = document(data, length, password), let page = doc.page(at: Int(page)), let points = size(page),
              let first = picture(page, points, 300.0 / 72, 0), let (_, middles) = recognise(first, points)
        else { return nil }
        let turn = tilt(middles, points)
        var out = "turn\t\(turn)\n"
        for i in 0..<count {
            let read = autoreleasepool { () -> [Word]? in
                picture(page, points, 300.0 / 72 * zooms[i], turn).flatMap { recognise($0, points)?.0 }
            }
            guard let read else { return nil }
            for w in read {
                out += "\(i)\t\((w.a.y + w.b.y) / 2)\t\(w.a.x)\t\(w.b.x)\t\(w.h)\t\(w.text)\n"
            }
        }
        return text(out)
    }
}

/// The straightened page as a JPEG: "width<TAB>height<TAB>base64", the size in points.
@_cdecl("zanto_scan_draw")
public func zantoScanDraw(_ data: UnsafePointer<UInt8>, _ length: Int, _ password: UnsafePointer<CChar>?, _ page: Int32,
                          _ turn: Double) -> UnsafeMutablePointer<CChar>? {
    autoreleasepool { () -> UnsafeMutablePointer<CChar>? in
        guard let doc = document(data, length, password), let page = doc.page(at: Int(page)), let points = size(page),
              let image = picture(page, points, 1400 / points.width, turn)
        else { return nil }
        let out = NSMutableData()
        guard let jpeg = CGImageDestinationCreateWithData(out, "public.jpeg" as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(jpeg, image, [kCGImageDestinationLossyCompressionQuality: 0.6] as CFDictionary)
        guard CGImageDestinationFinalize(jpeg) else { return nil }
        return text("\(points.width)\t\(points.height)\t\((out as Data).base64EncodedString())")
    }
}
