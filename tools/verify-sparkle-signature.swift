// Verifies a Sparkle EdDSA signature over a file against a public key, the way an installed copy
// does before it installs an update. tools/release.sh runs it on every Mac feed item, so an item
// signed with a key the app does not trust is refused before any Mac is offered it.
//
// Usage: swift tools/verify-sparkle-signature.swift <file> <base64 signature> <base64 public key>
//
// The public key is the app's SUPublicEDKey. Exit status 0 means the signature verifies.

import CryptoKit
import Foundation

let arguments = CommandLine.arguments
guard arguments.count == 4 else {
    FileHandle.standardError.write(
        Data("usage: verify-sparkle-signature.swift <file> <signature> <public key>\n".utf8))
    exit(2)
}

guard let contents = FileManager.default.contents(atPath: arguments[1]) else {
    FileHandle.standardError.write(Data("Cannot read \(arguments[1]).\n".utf8))
    exit(1)
}
guard let signature = Data(base64Encoded: arguments[2]), !signature.isEmpty else {
    FileHandle.standardError.write(Data("The signature is not base64.\n".utf8))
    exit(1)
}
guard let keyData = Data(base64Encoded: arguments[3]),
    let key = try? Curve25519.Signing.PublicKey(rawRepresentation: keyData)
else {
    FileHandle.standardError.write(Data("The public key is not a base64 Ed25519 key.\n".utf8))
    exit(1)
}

if key.isValidSignature(signature, for: contents) {
    print("The signature verifies against the app's public key.")
    exit(0)
}
FileHandle.standardError.write(
    Data("The signature does not verify against the app's public key.\n".utf8))
exit(1)
