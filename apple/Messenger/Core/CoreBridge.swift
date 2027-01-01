import Foundation
import Network

/// Runs blocking calls into the Rust core off the main thread.
///
/// Every core call blocks (the long-poll in `sync` for up to 25 s), so calls
/// go to a GCD queue instead of Swift's cooperative thread pool, which must
/// never be blocked.
final class CoreQueue: @unchecked Sendable {
    private let queue = DispatchQueue(label: "com.qwantarc.messenger.core", qos: .userInitiated, attributes: .concurrent)
    /// Several at once, for when one hangs on a network that's gone. As
    /// urgent as the rest: it mostly waits, and then someone else waits for
    /// what it brings.
    private let pollQueue = DispatchQueue(label: "com.qwantarc.messenger.sync", qos: .userInitiated, attributes: .concurrent)

    func run<T>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            queue.async { continuation.resume(with: Result { try body() }) }
        }
    }

    /// For the long-poll loop, so it never takes a worker from `run`.
    func poll<T>(_ body: @escaping @Sendable () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { continuation in
            pollQueue.async { continuation.resume(with: Result { try body() }) }
        }
    }
}

/// Reads something from the core again, one at a time. Asking during one waits
/// for the next, with everyone else who does: so what was just done is always
/// in it, and an older answer never comes last.
@MainActor
final class Rereading {
    private var running: Task<Void, Never>?
    private var next: Task<Void, Never>?

    func callAsFunction(_ read: @escaping @MainActor () async -> Void) async {
        if next == nil {
            let before = running
            next = Task {
                await before?.value
                (running, next) = (next, nil)
                await read()
            }
        }
        await next?.value
    }
}

/// Says when the device's connection goes, comes back, or is another one.
final class NetworkWatch: @unchecked Sendable {
    private struct Route: Equatable {
        let isOnline: Bool
        let interface: String?
    }

    private let monitor = NWPathMonitor()
    private var route: Route?

    init(_ changed: @escaping @MainActor (_ isOnline: Bool) -> Void) {
        monitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let now = Route(isOnline: path.status == .satisfied, interface: path.availableInterfaces.first?.name)
            // The first only says how things are.
            let isNews = route != nil && route != now
            route = now
            if isNews { Task { @MainActor in changed(now.isOnline) } }
        }
        monitor.start(queue: DispatchQueue(label: "com.qwantarc.messenger.network"))
    }

    /// Whether the device has a connection at all, as far as it knows.
    var isConnected: Bool { monitor.currentPath.status == .satisfied }

    deinit { monitor.cancel() }
}

enum AppError: LocalizedError {
    case notReady

    var errorDescription: String? {
        switch self {
        case .notReady: return "The app is still starting."
        }
    }
}

extension Error {
    /// The message the Rust core wrote for this error, fit to show to people.
    var userMessage: String {
        guard let error = self as? MessengerError else { return localizedDescription }
        switch error {
        case .NotRegistered(let message), .AlreadyRegistered(let message), .UsernameTaken(let message),
             .UserNotFound(let message), .NoKeyPackages(let message), .InvalidInput(let message),
             .ConversationNotFound(let message), .NotAMember(let message), .BadRecoveryKey(let message),
             .Network(let message), .Server(let message), .Storage(let message), .Encryption(let message),
             .Internal(let message):
            return message
        }
    }

    var isNetworkError: Bool {
        if case .Network = self as? MessengerError { return true }
        return false
    }
}

enum AppFiles {
    /// Where the core keeps its database, encrypted with a key kept in the
    /// Keychain on this device only. Excluded from device backups too: the
    /// key couldn't come along to open it anyway.
    static func dataDirectory() throws -> URL {
        var url = try FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("Messenger", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try url.setResourceValues(values)
        return url
    }
}
