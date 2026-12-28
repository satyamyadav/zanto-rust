// Make the ten statements of testdata/scan-trial look scanned: each page a grey picture with tilt,
// blur, noise and compression, in a PDF that holds only pictures.
//
//   swiftc -O scripts/make-scans.swift -o /tmp/make-scans && /tmp/make-scans <repo>/testdata
import AppKit
import CoreImage
import PDFKit

// dpi tilt blur noise paper ink jpegQuality scale. Good 300 dpi, plain 200 dpi, faint and small.
let profiles: [Character: [Double]] = [
    "A": [300, 0.4, 1.0, 6, 238, 35, 0.6, 1], "B": [200, -0.7, 0.8, 9, 225, 55, 0.45, 1],
    "C": [200, 1.0, 1.1, 14, 205, 80, 0.3, 0.8],
]
let data = URL(fileURLWithPath: CommandLine.arguments[1])
let names = try FileManager.default.contentsOfDirectory(atPath: data.appendingPathComponent("scan-trial").path)
    .filter { $0.hasSuffix(".pdf") }.sorted()
try FileManager.default.createDirectory(at: data.appendingPathComponent("scans"), withIntermediateDirectories: true)
for (number, name) in names.enumerated() {
    scan(data.appendingPathComponent("scan-trial/" + name), data.appendingPathComponent("scans/" + name),
         profiles[Array("AABABBABAC")[number]]!, seed: number + 1)
}

func scan(_ input: URL, _ output: URL, _ p: [Double], seed start: Int) {
    let (dpi, tilt, blur, noise, paper, ink, q, scale) = (p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7])
    var seed = UInt64(start) &* 0x9E37_79B9_7F4A_7C15 | 1
    func rnd() -> Double {  // xorshift
        seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17
        return Double(seed >> 11) / Double(1 << 53)
    }
    func gauss() -> Double { (-2 * log(max(rnd(), 1e-12))).squareRoot() * cos(2 * .pi * rnd()) }
    let doc = PDFDocument(url: input)!
    let gray = CGColorSpaceCreateDeviceGray()
    let ci = CIContext(options: [.workingColorSpace: NSNull()])
    var box0 = CGRect.zero
    let out = CGContext(output as CFURL, mediaBox: &box0, nil)!

    for p in 0..<doc.pageCount {
        let page = doc.page(at: p)!
        let box = page.bounds(for: .mediaBox)
        let (w, h) = (Int(box.width * dpi / 72), Int(box.height * dpi / 72))
        let c = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w, space: gray,
                          bitmapInfo: CGImageAlphaInfo.none.rawValue)!
        c.setFillColor(gray: 1, alpha: 1)
        c.fill(CGRect(x: 0, y: 0, width: w, height: h))
        c.interpolationQuality = .high
        c.translateBy(x: Double(w) / 2, y: Double(h) / 2)
        // Pages of one stack don't all lie the same way.
        c.rotate(by: (tilt * (p % 2 == 0 ? 1 : -0.6)) * .pi / 180)
        c.scaleBy(x: scale * dpi / 72, y: scale * dpi / 72)
        c.translateBy(x: -box.width / 2, y: -box.height / 2)
        page.draw(with: .mediaBox, to: c)
        let blurred = CIImage(cgImage: c.makeImage()!, options: [.colorSpace: NSNull()]).clampedToExtent()
            .applyingGaussianBlur(sigma: blur).cropped(to: CGRect(x: 0, y: 0, width: w, height: h))
        var px = [UInt8](repeating: 0, count: w * h)
        ci.render(blurred, toBitmap: &px, rowBytes: w, bounds: CGRect(x: 0, y: 0, width: w, height: h),
                  format: .R8, colorSpace: nil)
        for y in 0..<h {
            for x in 0..<w {
                let v = Double(px[y * w + x]) / 255
                // Darker towards one corner, like a lid that isn't quite shut.
                let light = paper - 18 * Double(x) / Double(w) * Double(y) / Double(h)
                px[y * w + x] = UInt8(max(0, min(255, ink + v * (light - ink) + noise * gauss())))
            }
        }
        let img = CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: w, space: gray,
                          bitmapInfo: CGBitmapInfo(rawValue: 0), provider: CGDataProvider(data: Data(px) as CFData)!,
                          decode: nil, shouldInterpolate: false, intent: .defaultIntent)!
        let jpeg = NSBitmapImageRep(cgImage: img).representation(using: .jpeg, properties: [.compressionFactor: q])!
        let pic = CGImage(jpegDataProviderSource: CGDataProvider(data: jpeg as CFData)!, decode: nil,
                          shouldInterpolate: false, intent: .defaultIntent)!
        var m = CGRect(x: 0, y: 0, width: box.width, height: box.height)
        out.beginPage(mediaBox: &m)
        out.draw(pic, in: m)
        out.endPage()
    }
    out.closePDF()
}
