import Foundation
import Observation
import UserNotifications
#if os(iOS)
import BackgroundTasks
import UIKit
#elseif os(macOS)
import AppKit
#endif

/// Notifications for new messages.
///
/// The app always writes notifications itself, from what it decrypted: after
/// each sync it posts one for every new message that isn't on screen. A push
/// only wakes the app; it comes from Apple's push service when the server has
/// an APNs key and this build is signed for push, which takes a paid Apple
/// developer account. Without push, the Mac shows notifications while
/// Messenger runs (also with its window closed), and the iPhone while
/// Messenger is open, sharing location, or checking in the background.
@MainActor
@Observable
final class MessageNotifications: NSObject {
    /// Whether pushes can wake this device.
    enum Push: Equatable {
        /// Not looked at yet, or notifications are off.
        case unknown
        /// The server has no APNs key, so it can't wake Apple devices.
        case serverCantPush
        /// This build isn't signed for push (a free Apple developer account).
        case notSigned
        case registering
        case on
        case failed(String)
    }

    static let shared = MessageNotifications()

    private(set) var enabled: Bool
    /// Names and message text in notifications, or just "New message".
    private(set) var previews: Bool
    private(set) var authorization: UNAuthorizationStatus = .notDetermined
    private(set) var push: Push = .unknown

    /// Opens the chat of a tapped notification.
    /// A notification was tapped: the chat, and the thread if it's a reply in one.
    @ObservationIgnored var onOpen: ((String, String?) -> Void)?
    /// A push arrived while the app runs: time to sync.
    @ObservationIgnored var onPush: (() -> Void)?
    /// A call's notification was used: its id, and whether to answer it.
    @ObservationIgnored var onCall: ((String, Bool) -> Void)?
    /// Apple handed out a device token, for the server.
    @ObservationIgnored var onToken: ((Data) -> Void)?

    @ObservationIgnored private let center = UNUserNotificationCenter.current()
    private static let enabledKey = "notifications.enabled"
    private static let previewsKey = "notifications.previews"

    private override init() {
        let defaults = UserDefaults.standard
        enabled = defaults.object(forKey: Self.enabledKey) as? Bool ?? true
        previews = defaults.object(forKey: Self.previewsKey) as? Bool ?? true
        super.init()
        // Before launch finishes, so tapping a notification that launched the app is seen.
        center.delegate = self
        func category(_ identifier: String, answer: String, decline: String) -> UNNotificationCategory {
            UNNotificationCategory(
                identifier: identifier,
                actions: [
                    UNNotificationAction(identifier: Self.answerAction, title: answer, options: [.foreground]),
                    UNNotificationAction(identifier: Self.declineAction, title: decline, options: [.destructive]),
                ],
                intentIdentifiers: []
            )
        }
        center.setNotificationCategories([
            category(Self.callCategory, answer: "Answer", decline: "Decline"),
            category(Self.groupCallCategory, answer: "Join", decline: "Not now"),
        ])
    }

    private static let callCategory = "call"
    private static let groupCallCategory = "group-call"
    nonisolated private static let answerAction = "answer"
    nonisolated private static let declineAction = "decline"

    // MARK: - Settings

    func setEnabled(_ on: Bool) {
        enabled = on
        UserDefaults.standard.set(on, forKey: Self.enabledKey)
        if !on {
            push = .unknown
            clearAll()
        }
    }

    func setPreviews(_ on: Bool) {
        previews = on
        UserDefaults.standard.set(on, forKey: Self.previewsKey)
    }

    /// The account left this device: nothing on screen, settings back to the start.
    func forget() {
        push = .unknown
        clearAll()
        UserDefaults.standard.removeObject(forKey: Self.enabledKey)
        UserDefaults.standard.removeObject(forKey: Self.previewsKey)
        enabled = true
        previews = true
    }

    // MARK: - Permission and push

    func refreshAuthorization() async {
        authorization = await center.notificationSettings().authorizationStatus
    }

    /// Asks once whether the app may show notifications.
    func requestAuthorizationIfNeeded() async {
        await refreshAuthorization()
        guard enabled, authorization == .notDetermined else { return }
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
        await refreshAuthorization()
    }

    /// Registers with Apple's push service, when the server can push (it has
    /// an APNs key). Apple answers through the app delegate.
    func registerForPushes(serverCanPush: Bool) {
        guard enabled else {
            push = .unknown
            return
        }
        guard serverCanPush else {
            push = .serverCantPush
            return
        }
        if push != .on { push = .registering }
        #if os(iOS)
        UIApplication.shared.registerForRemoteNotifications()
        #elseif os(macOS)
        NSApplication.shared.registerForRemoteNotifications()
        #endif
    }

    func didRegister(token: Data) {
        guard enabled else { return }
        onToken?(token)
    }

    func didFailToRegister(_ error: Error) {
        let text = error.localizedDescription
        // Builds without the push entitlement (a free account) end up here.
        push = text.contains("aps-environment") ? .notSigned : .failed(text)
    }

    /// The server took the token, or didn't.
    func tokenSent(_ error: String?) {
        push = error.map { .failed($0) } ?? .on
    }

    // MARK: - Showing and clearing

    /// Posts one notification per message, grouped by chat, leaving out the
    /// chats in `skipping` (on screen already).
    func show(_ notes: [MessageNotification], skipping: (MessageNotification) -> Bool) {
        guard enabled else { return }
        let shown = notes.filter { !skipping($0) }
        guard !shown.isEmpty else { return }
        removeDeliveredPushAlerts()
        for note in shown {
            let content = UNMutableNotificationContent()
            if previews {
                content.title = note.title
                switch (note.isGroup, note.threadRoot != nil) {
                case (true, true): content.subtitle = "\(note.senderName) in a thread"
                case (true, false): content.subtitle = note.senderName
                case (false, true): content.subtitle = "In a thread"
                case (false, false): break
                }
                content.body = note.text
            } else {
                // Nothing about who or what; the chat shows it once opened.
                content.title = "Messenger"
                content.body = "New message"
            }
            content.sound = .default
            content.threadIdentifier = note.conversationId
            var info = ["conversationId": note.conversationId]
            if let thread = note.threadRoot { info["threadRoot"] = thread }
            content.userInfo = info
            center.add(UNNotificationRequest(identifier: note.messageId, content: content, trigger: nil))
        }
    }

    /// Someone's calling while the app isn't in front; in front, the call itself shows.
    func showCall(_ ongoing: OngoingCall) {
        guard enabled else { return }
        let call = ongoing.call
        let what = call.video ? "video call" : "call"
        let content = UNMutableNotificationContent()
        content.title = previews ? ongoing.name : "Messenger"
        content.body = call.isGroup && previews ? "\(call.startedBy) started a \(what)" : "Incoming \(what)"
        content.sound = .default
        content.categoryIdentifier = call.isGroup ? Self.groupCallCategory : Self.callCategory
        content.userInfo = ["callId": call.id]
        center.add(UNNotificationRequest(identifier: "call-\(call.id)", content: content, trigger: nil))
    }

    func clearCall(_ id: String) {
        center.removeDeliveredNotifications(withIdentifiers: ["call-\(id)"])
    }

    /// The chat was opened: its notifications have done their job.
    func clear(conversationId: String) {
        Task {
            let delivered = await center.deliveredNotifications()
            let ids = delivered.filter { $0.request.content.threadIdentifier == conversationId }.map(\.request.identifier)
            if !ids.isEmpty { center.removeDeliveredNotifications(withIdentifiers: ids) }
        }
    }

    /// The messages with a notification on screen.
    func shownMessages() async -> [String] {
        await center.deliveredNotifications()
            .filter { $0.request.content.userInfo["conversationId"] != nil }
            .map(\.request.identifier)
    }

    func clear(messageIds: [String]) {
        if !messageIds.isEmpty { center.removeDeliveredNotifications(withIdentifiers: messageIds) }
    }

    func clearAll() {
        center.removeAllDeliveredNotifications()
        setBadge(0)
    }

    /// Unread messages on the app icon.
    func setBadge(_ count: Int) {
        guard enabled || count == 0 else { return }
        center.setBadgeCount(count) { _ in }
    }

    /// "New message" alerts from pushes, once the app has shown the messages themselves.
    private func removeDeliveredPushAlerts() {
        Task {
            let delivered = await center.deliveredNotifications()
            let ids = delivered.filter { $0.request.trigger is UNPushNotificationTrigger }.map(\.request.identifier)
            if !ids.isEmpty { center.removeDeliveredNotifications(withIdentifiers: ids) }
        }
    }
}

extension MessageNotifications: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        guard notification.request.trigger is UNPushNotificationTrigger else {
            return [.banner, .list, .sound]
        }
        // A wake-up while the app runs: it fetches and shows the messages itself.
        await MainActor.run { self.onPush?() }
        return []
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse
    ) async {
        let info = response.notification.request.content.userInfo
        if let callId = info["callId"] as? String {
            let action = response.actionIdentifier
            await MainActor.run {
                // A plain tap only opens the app, where the call shows.
                if action == Self.answerAction { self.onCall?(callId, true) }
                if action == Self.declineAction { self.onCall?(callId, false) }
            }
            return
        }
        let conversationId = info["conversationId"] as? String
        let thread = info["threadRoot"] as? String
        await MainActor.run {
            if let conversationId {
                self.onOpen?(conversationId, thread)
            } else {
                self.onPush?()
            }
        }
    }
}

/// Hands Apple's push registration results to `MessageNotifications`.
#if os(iOS)
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        _ = MessageNotifications.shared
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        MessageNotifications.shared.didRegister(token: deviceToken)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        MessageNotifications.shared.didFailToRegister(error)
    }
}

/// iOS wakes the app now and then to check for messages, as it sees fit: the
/// way to get notifications on an iPhone without push.
enum BackgroundRefresh {
    static let identifier = "com.qwantarc.messenger.refresh"

    static func schedule() {
        let request = BGAppRefreshTaskRequest(identifier: identifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }
}
#elseif os(macOS)
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        _ = MessageNotifications.shared
    }

    func application(_ application: NSApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        MessageNotifications.shared.didRegister(token: deviceToken)
    }

    func application(_ application: NSApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        MessageNotifications.shared.didFailToRegister(error)
    }
}
#endif
