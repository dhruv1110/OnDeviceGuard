// Project-authored transport preflight; detection and policy decisions remain in Rust.
import Foundation

public extension GuardEngine {
    /// Reject oversized strings before creating the UTF-16 array and FFI copies.
    func captureText(_ text: String) throws -> TextSnapshot {
        guard text.utf8.count <= Int(maxInputBytes()) else { throw GuardError.InputTooLarge }
        return try captureUtf16(input: Array(text.utf16))
    }
}
