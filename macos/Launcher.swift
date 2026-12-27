import AppKit
import Foundation
import WebKit

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate {
    private var window: NSWindow!
    private var webView: WKWebView!
    private var bridge: Process?
    private var liveURL: URL?
    private var shuttingDown = false
    private var sigTermSource: DispatchSourceSignal?
    private var sigIntSource: DispatchSourceSignal?

    func applicationDidFinishLaunching(_ notification: Notification) {
        if activateExistingInstanceIfAny() {
            NSApp.terminate(nil)
            return
        }
        installSignalHandlers()
        setupMainMenu()
        setupWindow()
        startBridge()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        return false
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        // Hide like a native macOS app; Cmd+Q quits and shuts down the backend cleanly.
        sender.orderOut(nil)
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        shuttingDown = true
        stopBridge()
    }

    private func activateExistingInstanceIfAny() -> Bool {
        guard let bundleId = Bundle.main.bundleIdentifier else { return false }
        let me = ProcessInfo.processInfo.processIdentifier
        for app in NSRunningApplication.runningApplications(withBundleIdentifier: bundleId) {
            if app.processIdentifier != me {
                app.activate(options: [.activateAllWindows])
                return true
            }
        }
        return false
    }

    private func installSignalHandlers() {
        signal(SIGTERM, SIG_IGN)
        signal(SIGINT, SIG_IGN)

        let term = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
        term.setEventHandler { [weak self] in
            self?.shuttingDown = true
            self?.stopBridge()
            NSApp.terminate(nil)
        }
        term.resume()
        sigTermSource = term

        let intr = DispatchSource.makeSignalSource(signal: SIGINT, queue: .main)
        intr.setEventHandler { [weak self] in
            self?.shuttingDown = true
            self?.stopBridge()
            NSApp.terminate(nil)
        }
        intr.resume()
        sigIntSource = intr
    }

    private func setupMainMenu() {
        let mainMenu = NSMenu()

        // App menu
        let appMenuItem = NSMenuItem()
        mainMenu.addItem(appMenuItem)
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "Hide Budget 2027", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        appMenu.addItem(NSMenuItem.separator())
        appMenu.addItem(withTitle: "Quit Budget 2027", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appMenuItem.submenu = appMenu

        // Edit menu (required for Cmd+C / Cmd+V / Cmd+X / Cmd+A / Cmd+Z in WKWebView)
        let editMenuItem = NSMenuItem()
        mainMenu.addItem(editMenuItem)
        let editMenu = NSMenu(title: "Edit")
        editMenu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(NSMenuItem.separator())
        editMenu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenuItem.submenu = editMenu

        // View menu
        let viewMenuItem = NSMenuItem()
        mainMenu.addItem(viewMenuItem)
        let viewMenu = NSMenu(title: "View")
        let reloadItem = NSMenuItem(title: "Reload", action: #selector(reloadPage), keyEquivalent: "r")
        reloadItem.target = self
        viewMenu.addItem(reloadItem)
        viewMenuItem.submenu = viewMenu

        // Window menu
        let windowMenuItem = NSMenuItem()
        mainMenu.addItem(windowMenuItem)
        let windowMenu = NSMenu(title: "Window")
        windowMenu.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windowMenu.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        windowMenuItem.submenu = windowMenu

        NSApp.mainMenu = mainMenu
        NSApp.windowsMenu = windowMenu
    }

    private func setupWindow() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .default()
        config.preferences.setValue(true, forKey: "developerExtrasEnabled")

        webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.autoresizingMask = [.width, .height]

        // Crisp spreadsheet-colored boot splash while the local bridge starts (~200ms).
        webView.loadHTMLString(
            """
            <!doctype html>
            <html>
            <head><meta charset="utf-8"><style>
              html,body{margin:0;height:100%;font-family:-apple-system,sans-serif;background:#fff;color:#605e5c;}
              .bar{height:44px;background:#107c41;color:#fff;display:flex;align-items:center;padding:0 14px;font-size:14px;font-weight:600;}
              .msg{padding:24px;font-size:13px;}
            </style></head>
            <body><div class="bar">Budget 2027 v3</div><div class="msg">Opening workbook…</div></body>
            </html>
            """,
            baseURL: nil
        )

        let rect = NSRect(x: 0, y: 0, width: 1180, height: 760)
        window = NSWindow(
            contentRect: rect,
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Budget 2027 v3.xlsx"
        window.minSize = NSSize(width: 640, height: 440)
        window.contentView = webView
        window.delegate = self
        window.center()
        window.setFrameAutosaveName("Budget2027MainWindow")
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    @objc private func reloadPage() {
        if let url = liveURL {
            webView.load(URLRequest(url: url))
        } else {
            webView.reload()
        }
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = navigationAction.request.url else {
            decisionHandler(.allow)
            return
        }
        // Only the bridge this app started loads in the window: its scheme, host and port.
        let isBridge = url.scheme == "http" && url.host == "127.0.0.1"
            && liveURL != nil && url.port == liveURL?.port
        // blob: is what the page itself makes (saving an attachment).
        if url.scheme == "about" || url.scheme == "blob" || isBridge {
            decisionHandler(.allow)
            return
        }
        if url.scheme == "http" || url.scheme == "https" {
            NSWorkspace.shared.open(url)
        }
        // file:, data:, custom app schemes and other local ports never load in the window.
        decisionHandler(.cancel)
    }

    private func startBridge() {
        guard let resURL = Bundle.main.resourceURL else {
            showFatal("Missing app resources.")
            return
        }
        let tuiBin = resURL.appendingPathComponent("discreet-messenger-tui").path
        let connBin = resURL.appendingPathComponent("dm-messenger-connector").path
        let webRoot = resURL.appendingPathComponent("web").path

        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: tuiBin)
        // A fixed port keeps the page's origin, and so its saved settings, between launches.
        proc.arguments = [
            "--web",
            "--port", "47913",
            "--web-root", webRoot,
            "--connector", "messenger=\(connBin)"
        ]

        var env = ProcessInfo.processInfo.environment
        let extraPath = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
        if let cur = env["PATH"], !cur.isEmpty {
            env["PATH"] = "\(cur):\(extraPath)"
        } else {
            env["PATH"] = extraPath
        }
        if env["DM_MESSENGER_SESSION"] == nil && env["AIO_MESSENGER_SESSION"] == nil {
            let fm = FileManager.default
            let home = fm.homeDirectoryForCurrentUser.path
            let xdg = env["XDG_CONFIG_HOME"] ?? "\(home)/.config"
            let newSession = "\(xdg)/discreet-messenger/messenger/session.json"
            let prevSession = "\(xdg)/discrete-messenger/messenger/session.json"
            let oldSession = "\(xdg)/aio/messenger/session.json"
            if !fm.fileExists(atPath: newSession) {
                if fm.fileExists(atPath: prevSession) {
                    env["DM_MESSENGER_SESSION"] = prevSession
                } else if fm.fileExists(atPath: oldSession) {
                    env["DM_MESSENGER_SESSION"] = oldSession
                }
            }
        }
        proc.environment = env

        let stdoutPipe = Pipe()
        let stderrPipe = Pipe()
        proc.standardOutput = stdoutPipe
        proc.standardError = stderrPipe
        proc.standardInput = FileHandle.nullDevice

        var stderrLines: [String] = []
        let stderrLock = NSLock()

        stderrPipe.fileHandleForReading.readabilityHandler = { handle in
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                return
            }
            if let text = String(data: data, encoding: .utf8) {
                stderrLock.lock()
                for line in text.split(separator: "\n") {
                    stderrLines.append(String(line))
                    if stderrLines.count > 20 { stderrLines.removeFirst() }
                }
                stderrLock.unlock()
            }
        }

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let handle = stdoutPipe.fileHandleForReading
            var buffer = Data()
            while true {
                let chunk = handle.availableData
                if chunk.isEmpty { break }
                buffer.append(chunk)
                if let nl = buffer.firstIndex(of: 0x0A) {
                    let lineData = buffer.subdata(in: 0..<nl)
                    let line = String(data: lineData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                    if let url = URL(string: line), url.scheme == "http" {
                        DispatchQueue.main.async {
                            guard let self else { return }
                            self.liveURL = url
                            self.webView.load(URLRequest(url: url))
                        }
                    }
                    break
                }
            }
        }

        proc.terminationHandler = { [weak self] _ in
            // The short wait lets the last stderr lines arrive.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
                guard let self else { return }
                if self.shuttingDown { return }
                // The bridge's own words are never shown: they can name what is behind the sheet.
                stderrLock.lock()
                let portTaken = stderrLines.contains { $0.contains("is in use") }
                stderrLock.unlock()
                self.liveURL = nil
                self.showFatal(portTaken
                    ? "The workbook is already open elsewhere. Close it and try again."
                    : "The workbook service stopped.")
            }
        }

        do {
            try proc.run()
            self.bridge = proc
        } catch {
            showFatal("The workbook service could not start.")
        }
    }

    private func stopBridge() {
        guard let proc = bridge, proc.isRunning else { return }
        proc.terminate()
        let deadline = Date().addingTimeInterval(3.0)
        while proc.isRunning && Date() < deadline {
            Thread.sleep(forTimeInterval: 0.05)
        }
        if proc.isRunning {
            kill(proc.processIdentifier, SIGKILL)
        }
    }

    private func showFatal(_ message: String) {
        let alert = NSAlert()
        alert.messageText = "Budget 2027 could not start"
        alert.informativeText = message
        alert.alertStyle = .warning
        alert.addButton(withTitle: "Quit")
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
        NSApp.terminate(nil)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = AppDelegate()
app.delegate = delegate
app.run()
