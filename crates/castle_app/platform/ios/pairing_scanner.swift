import AVFoundation
import UIKit
import VisionKit

// The Sync panel owns the scanner. All callbacks, including release while
// the camera permission prompt is up, run on the main actor.
typealias PairingReply = @convention(c) (UnsafeRawPointer, Int32, UnsafePointer<UInt8>?, Int) -> Bool

@MainActor @_cdecl("castle_pairing_scan")
func scanPairingCode(_ context: UnsafeRawPointer, _ reply: @escaping PairingReply) -> UnsafeMutableRawPointer {
    let scanner = PairingScanner()
    scanner.reply = { status, text in
        guard var text else { return reply(context, status.rawValue, nil, 0) }
        return text.withUTF8 { reply(context, status.rawValue, $0.baseAddress, $0.count) }
    }
    Task { await scanner.openCamera() }
    return Unmanaged.passRetained(scanner).toOpaque()
}

@MainActor @_cdecl("castle_pairing_scan_release")
func releasePairingScanner(_ handle: UnsafeMutableRawPointer) {
    Unmanaged<PairingScanner>.fromOpaque(handle).takeRetainedValue().close()
}

@MainActor private final class PairingScanner: UINavigationController, DataScannerViewControllerDelegate {
    enum Status: Int32 { case cancelled, denied, unavailable, code }
    var reply: ((Status, String?) -> Bool)?
    private var scanner: DataScannerViewController? { topViewController as? DataScannerViewController }

    func openCamera() async {
        guard reply != nil else { return }
        guard DataScannerViewController.isSupported else { return finish(.unavailable) }
        guard await AVCaptureDevice.requestAccess(for: .video) else { return cameraUnavailable() }
        guard reply != nil else { return }
        guard DataScannerViewController.isAvailable,
              let root = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene })
                .first(where: { $0.activationState != .background && $0.keyWindow != nil })?
                .keyWindow?.rootViewController,
              root.viewIfLoaded?.window != nil, root.presentedViewController == nil
        else { return finish(.unavailable) }

        let camera = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            isHighFrameRateTrackingEnabled: false,
            isHighlightingEnabled: true
        )
        camera.delegate = self
        camera.title = "Scan QR code"
        camera.navigationItem.leftBarButtonItem = UIBarButtonItem(
            barButtonSystemItem: .cancel, target: self, action: #selector(cancel))
        setViewControllers([camera], animated: false)
        modalPresentationStyle = .fullScreen
        root.present(self, animated: !UIAccessibility.isReduceMotionEnabled) {
            // The panel may have closed during UIKit's presentation animation.
            guard self.reply != nil else { return self.dismiss(animated: false) }
            do { try camera.startScanning() } catch { self.cameraUnavailable() }
        }
    }

    override var keyCommands: [UIKeyCommand]? {
        [UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(cancel))]
    }

    override func accessibilityPerformEscape() -> Bool {
        cancel()
        return true
    }

    @objc private func cancel() { finish(.cancelled) }

    private func cameraUnavailable() {
        finish(AVCaptureDevice.authorizationStatus(for: .video) == .denied ? .denied : .unavailable)
    }

    func dataScanner(_ scanner: DataScannerViewController,
                     becameUnavailableWithError error: DataScannerViewController.ScanningUnavailable) {
        cameraUnavailable()
    }

    func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem],
                     allItems: [RecognizedItem]) {
        for case .barcode(let barcode) in items {
            // Only Castle's pairing parser can accept a code. Never open a
            // detected URL or show its contents in the camera.
            if reply?(.code, barcode.payloadStringValue) == true {
                close()
                return
            }
            if scanner.navigationItem.prompt == nil {
                let hint = "Use the QR code from Sync & devices."
                scanner.navigationItem.prompt = hint
                UIAccessibility.post(notification: .announcement, argument: hint)
            }
        }
    }

    private func finish(_ status: Status) {
        _ = reply?(status, nil)
        close()
    }

    func close() {
        guard reply != nil else { return }
        reply = nil
        scanner?.delegate = nil
        scanner?.stopScanning()
        if presentingViewController != nil && !isBeingPresented {
            dismiss(animated: !UIAccessibility.isReduceMotionEnabled)
        }
    }
}
