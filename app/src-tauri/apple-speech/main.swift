// The Mac's own speech recognition, for Almanac: Apple's SpeechAnalyzer (macOS 26 and later),
// which always runs on the computer and never sends audio to Apple. Almanac runs this as a helper
// and reads one JSON object per line from it.
//
//   apple-speech status [--locale ID]               can it run here, and is the language's model installed?
//   apple-speech install [--locale ID]              gets Apple's model for the language, with progress
//   apple-speech transcribe FILE... [--locale ID]   the text of each audio file
//
// --locale takes a language such as en-US; without it, the Mac's own language. Installing is the
// only step that uses the network: macOS downloads the language's model from Apple, as it does for
// dictation.

import AVFoundation
import Foundation
import Speech

func emit(_ object: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else { return }
    FileHandle.standardOutput.write(data + Data("\n".utf8))
}

func fail(_ message: String) -> Never {
    emit(["error": message])
    exit(1)
}

@available(macOS 26, *)
func statusName(_ status: AssetInventory.Status) -> String {
    switch status {
    case .installed: return "installed"
    case .downloading: return "downloading"
    case .supported: return "supported"
    default: return "unsupported"
    }
}

@available(macOS 26, *)
func transcribe(_ url: URL, locale: Locale) async throws -> String {
    let transcriber = SpeechTranscriber(locale: locale, preset: .transcription)
    // The model stays loaded between files.
    let options = SpeechAnalyzer.Options(priority: .userInitiated, modelRetention: .processLifetime)
    let analyzer = SpeechAnalyzer(modules: [transcriber], options: options)
    let collected = Task {
        var text = ""
        for try await result in transcriber.results where result.isFinal {
            text += String(result.text.characters)
        }
        return text
    }
    let file = try AVAudioFile(forReading: url)
    if let end = try await analyzer.analyzeSequence(from: file) {
        try await analyzer.finalizeAndFinish(through: end)
    } else {
        await analyzer.cancelAndFinishNow()
    }
    return try await collected.value.trimmingCharacters(in: .whitespacesAndNewlines)
}

@available(macOS 26, *)
func run(_ command: String, files: [String], localeID: String?) async {
    let report = command == "status"
    guard SpeechTranscriber.isAvailable else {
        emit(["available": false, "reason": "This Mac can't run Apple's speech recognition."])
        exit(report ? 0 : 1)
    }
    let wanted = localeID.map { Locale(identifier: $0) } ?? Locale.current
    guard let locale = await SpeechTranscriber.supportedLocale(equivalentTo: wanted) else {
        emit(["available": true, "locale": wanted.identifier(.bcp47), "status": "unsupported"])
        exit(report ? 0 : 1)
    }
    let tag = locale.identifier(.bcp47)
    let module = SpeechTranscriber(locale: locale, preset: .transcription)
    switch command {
    case "status":
        emit(["available": true, "locale": tag, "status": statusName(await AssetInventory.status(forModules: [module]))])
    case "install":
        do {
            if let request = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
                let progress = request.progress
                let watcher = Task {
                    while !Task.isCancelled {
                        emit(["progress": progress.fractionCompleted])
                        try? await Task.sleep(for: .milliseconds(500))
                    }
                }
                defer { watcher.cancel() }
                try await request.downloadAndInstall()
            }
            emit(["available": true, "locale": tag, "status": "installed"])
        } catch {
            fail("macOS couldn't get its speech model for \(tag): \(error.localizedDescription)")
        }
    case "transcribe":
        guard await AssetInventory.status(forModules: [module]) == .installed else {
            fail("macOS's speech model for \(tag) isn't installed yet.")
        }
        for path in files {
            do {
                emit(["file": path, "text": try await transcribe(URL(fileURLWithPath: path), locale: locale)])
            } catch {
                emit(["file": path, "error": error.localizedDescription])
            }
        }
    default:
        fail("Unknown command \(command). Use status, install or transcribe.")
    }
}

var args = Array(CommandLine.arguments.dropFirst())
var localeID: String?
if let i = args.firstIndex(of: "--locale") {
    guard i + 1 < args.count else { fail("--locale needs a language, such as en-US.") }
    localeID = args[i + 1]
    args.removeSubrange(i...(i + 1))
}
guard let command = args.first else { fail("Usage: apple-speech status|install|transcribe FILE... [--locale ID]") }
if #available(macOS 26, *) {
    await run(command, files: Array(args.dropFirst()), localeID: localeID)
} else {
    emit(["available": false, "reason": "Needs macOS 26 or later."])
    exit(command == "status" ? 0 : 1)
}
