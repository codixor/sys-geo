import Foundation
import UIKit

@_silgen_name("sys_geo_ios_proof_run")
private func sys_geo_ios_proof_run() -> UnsafeMutablePointer<CChar>?

@_silgen_name("sys_geo_ios_proof_string_free")
private func sys_geo_ios_proof_string_free(_ pointer: UnsafeMutablePointer<CChar>?)

private func emitProofOutput(_ output: String) {
    FileHandle.standardOutput.write(Data(output.utf8))
    FileHandle.standardOutput.write(Data("\n".utf8))
    NSLog("%@", output)
}

private func runProof() {
    guard let pointer = sys_geo_ios_proof_run() else {
        emitProofOutput("proof-run-null")
        return
    }

    let output = String(cString: pointer)
    sys_geo_ios_proof_string_free(pointer)
    emitProofOutput(output)
}

private final class ProofViewController: UIViewController {
    override func loadView() {
        let view = UIView()
        view.backgroundColor = .systemBackground
        self.view = view
    }
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let windowScene = scene as? UIWindowScene else {
            emitProofOutput("proof-scene-error=MissingWindowScene")
            return
        }

        let window = UIWindow(windowScene: windowScene)
        window.rootViewController = ProofViewController()
        window.makeKeyAndVisible()
        self.window = window

        // The Rust proof blocks this worker while UIKit delivers Core Location callbacks.
        DispatchQueue.global(qos: .userInitiated).async {
            runProof()
        }
    }
}

final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        configurationForConnecting connectingSceneSession: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(
            name: "sys-geo-proof",
            sessionRole: connectingSceneSession.role
        )
        configuration.delegateClass = SceneDelegate.self
        return configuration
    }
}

_ = autoreleasepool {
    UIApplicationMain(
        CommandLine.argc,
        CommandLine.unsafeArgv,
        nil,
        NSStringFromClass(AppDelegate.self)
    )
}
