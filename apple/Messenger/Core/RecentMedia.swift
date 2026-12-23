#if os(iOS)
import Photos
import PhotosUI
import UIKit

/// The newest photos and videos on this iPhone, to pick from in the card
/// under the composer. They're only shown: what isn't picked is never read,
/// and nothing of it leaves the phone.
///
/// Apple's own picker would need no permission, but it takes over the sheet
/// it's in, and the card with it. It's there for searching, and for whoever
/// would rather not allow this.
@MainActor
@Observable
final class RecentMedia: NSObject {
    /// What the person lets us see. Some: only the ones they chose.
    enum Access { case unasked, none, some, all }

    private(set) var access = Access.unasked
    /// The newest first. Nil until they've been looked up.
    private(set) var found: [PHAsset]?
    private var watching = false

    private static let most = 600

    /// Asks the first time.
    func open() async {
        access = switch await PHPhotoLibrary.requestAuthorization(for: .readWrite) {
        case .authorized: .all
        case .limited: .some
        default: .none
        }
        guard access != .none, !Task.isCancelled else { return }
        if !watching {
            watching = true
            PHPhotoLibrary.shared().register(self)
        }
        await look()
    }

    func close() {
        guard watching else { return }
        watching = false
        PHPhotoLibrary.shared().unregisterChangeObserver(self)
    }

    private func look() async {
        let most = Self.most
        found = await Task.detached(priority: .userInitiated) {
            // In the order they came in, as in the Photos app.
            let recents = PHAssetCollection.fetchAssetCollections(with: .smartAlbum, subtype: .smartAlbumUserLibrary, options: nil)
            guard let recents = recents.firstObject else { return [] }
            let all = PHAsset.fetchAssets(in: recents, options: nil)
            return all.objects(at: IndexSet(integersIn: max(0, all.count - most)..<all.count))
                .reversed()
                .filter { $0.mediaType == .image || $0.mediaType == .video }
        }.value
    }

    /// Which ones we may see, for someone who allowed only some.
    func chooseMore() {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        var top = scenes.compactMap(\.keyWindow).first?.rootViewController
        while let next = top?.presentedViewController { top = next }
        if let top { PHPhotoLibrary.shared().presentLimitedLibraryPicker(from: top) }
    }

    // MARK: - One of them

    /// How it looks, `side` pixels wide: at once if roughly, then sharply.
    nonisolated static func pictures(of asset: PHAsset, side: CGFloat) -> AsyncStream<UIImage> {
        AsyncStream { pictures in
            let options = PHImageRequestOptions()
            options.deliveryMode = .opportunistic
            options.resizeMode = .fast
            options.isNetworkAccessAllowed = true
            let request = PHImageManager.default().requestImage(
                for: asset, targetSize: CGSize(width: side, height: side), contentMode: .aspectFill, options: options
            ) { picture, info in
                if let picture { pictures.yield(picture) }
                if info?[PHImageResultIsDegradedKey] as? Bool != true { pictures.finish() }
            }
            pictures.onTermination = { _ in PHImageManager.default().cancelImageRequest(request) }
        }
    }

    /// The photo itself, to send. It may have to come from iCloud first.
    nonisolated static func photo(_ asset: PHAsset) async throws -> Data {
        let options = PHImageRequestOptions()
        options.deliveryMode = .highQualityFormat
        options.isNetworkAccessAllowed = true
        return try await withCheckedThrowingContinuation { done in
            PHImageManager.default().requestImageDataAndOrientation(for: asset, options: options) { data, _, _, _ in
                if let data { done.resume(returning: data) } else { done.resume(throwing: MediaError.unreadable) }
            }
        }
    }

    /// The video itself, as a file for whoever asks to delete.
    nonisolated static func video(_ asset: PHAsset) async throws -> URL {
        let parts = PHAssetResource.assetResources(for: asset)
        // As it was cut, if it was.
        guard let part = parts.first(where: { $0.type == .fullSizeVideo }) ?? parts.first(where: { $0.type == .video }) else {
            throw MediaError.unreadable
        }
        let ending = (part.originalFilename as NSString).pathExtension
        let file = AppFiles.outgoingFile(extension: ending.isEmpty ? "mov" : ending)
        let options = PHAssetResourceRequestOptions()
        options.isNetworkAccessAllowed = true
        do {
            try await PHAssetResourceManager.default().writeData(for: part, toFile: file, options: options)
        } catch {
            AppFiles.delete(file)
            throw MediaError.unreadable
        }
        return file
    }
}

extension RecentMedia: PHPhotoLibraryChangeObserver {
    nonisolated func photoLibraryDidChange(_ change: PHChange) {
        Task { @MainActor in await look() }
    }
}
#endif
