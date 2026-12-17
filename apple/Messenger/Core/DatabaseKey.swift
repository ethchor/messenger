import Foundation
import Security

/// The key the local database is encrypted with (SQLCipher): 32 random bytes,
/// made the first time and kept in the Keychain, on this device only (never
/// in a backup or on another device), and readable once the device has been
/// unlocked after starting, so background syncs can open the database.
enum DatabaseKey {
    private static let service = "com.qwantarc.messenger.database"
    private static let account = "key"
    private static let length = 32

    /// The key, made and kept the first time it's asked for.
    static func load() throws -> Data {
        if let existing = try read() {
            return existing
        }
        var key = Data(count: length)
        let made = key.withUnsafeMutableBytes { SecRandomCopyBytes(kSecRandomDefault, length, $0.baseAddress!) }
        guard made == errSecSuccess else { throw KeyError.random(made) }
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            kSecValueData as String: key,
        ]
        let added = SecItemAdd(item as CFDictionary, nil)
        guard added == errSecSuccess else { throw KeyError.keychain(added) }
        return key
    }

    /// Nil only when there's no key yet. Any other trouble (the Keychain still
    /// locked after a restart, say) is an error, never a reason to make a new
    /// key, which would leave the database unreadable.
    private static func read() throws -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let key = result as? Data, key.count == length else {
            throw KeyError.keychain(status)
        }
        return key
    }

    enum KeyError: LocalizedError {
        case random(OSStatus)
        case keychain(OSStatus)

        var errorDescription: String? {
            switch self {
            case .random(let status): return "Couldn't make a key for this device's messages (\(status))."
            case .keychain(let status): return "Couldn't get this device's key from the Keychain (\(status)). Unlock the device and try again."
            }
        }
    }
}
