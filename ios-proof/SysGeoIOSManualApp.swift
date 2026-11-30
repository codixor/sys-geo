import CoreLocation
import Foundation
import MapKit
import UIKit

@_silgen_name("sys_geo_ios_proof_run")
private func sys_geo_ios_proof_run() -> UnsafeMutablePointer<CChar>?

@_silgen_name("sys_geo_ios_proof_string_free")
private func sys_geo_ios_proof_string_free(_ pointer: UnsafeMutablePointer<CChar>?)

private final class ManualGeoViewController: UIViewController, CLLocationManagerDelegate {
    private let locationManager = CLLocationManager()
    private let statusLabel = UILabel()
    private let detailLabel = UILabel()
    private let outputView = UITextView()
    private let mapView = MKMapView()
    private let requestPermissionButton = UIButton(type: .system)
    private let nativeLocationButton = UIButton(type: .system)
    private let rustProbeButton = UIButton(type: .system)
    private let clearButton = UIButton(type: .system)
    private var annotation: MKPointAnnotation?

    override func viewDidLoad() {
        super.viewDidLoad()

        title = "sys-geo iOS Manual"
        view.backgroundColor = .systemBackground
        locationManager.delegate = self

        configureUI()
        refreshPermissionStatus()
        appendOutput("Ready. Use the buttons below to request permission or run a probe.")
    }

    private func configureUI() {
        statusLabel.font = .preferredFont(forTextStyle: .headline)
        statusLabel.numberOfLines = 0

        detailLabel.font = .preferredFont(forTextStyle: .subheadline)
        detailLabel.textColor = .secondaryLabel
        detailLabel.numberOfLines = 0
        detailLabel.text =
            "Native CLLocation drives the first prompt and plots the current emulator fix. The Rust sys-geo probe now records permission_status() and request_permission() before plotting the returned coordinates."

        outputView.isEditable = false
        outputView.isSelectable = true
        outputView.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        outputView.backgroundColor = .secondarySystemBackground
        outputView.layer.cornerRadius = 12
        outputView.textContainerInset = UIEdgeInsets(top: 12, left: 12, bottom: 12, right: 12)

        mapView.layer.cornerRadius = 16
        mapView.clipsToBounds = true
        mapView.showsCompass = true
        mapView.showsScale = true

        configureButton(
            requestPermissionButton,
            title: "Request Permission",
            action: #selector(requestPermissionTapped)
        )
        configureButton(
            nativeLocationButton,
            title: "Native CLLocation",
            action: #selector(nativeLocationTapped)
        )
        configureButton(
            rustProbeButton,
            title: "Rust sys-geo Probe",
            action: #selector(rustProbeTapped)
        )
        configureButton(clearButton, title: "Clear Output", action: #selector(clearOutputTapped))

        let buttonRowTop = UIStackView(arrangedSubviews: [requestPermissionButton, nativeLocationButton])
        buttonRowTop.axis = .horizontal
        buttonRowTop.spacing = 12
        buttonRowTop.distribution = .fillEqually

        let buttonRowBottom = UIStackView(arrangedSubviews: [rustProbeButton, clearButton])
        buttonRowBottom.axis = .horizontal
        buttonRowBottom.spacing = 12
        buttonRowBottom.distribution = .fillEqually

        let stack = UIStackView(arrangedSubviews: [
            statusLabel,
            detailLabel,
            buttonRowTop,
            buttonRowBottom,
            mapView,
            outputView,
        ])
        stack.axis = .vertical
        stack.spacing = 16
        stack.translatesAutoresizingMaskIntoConstraints = false

        view.addSubview(stack)

        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 16),
            stack.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.trailingAnchor, constant: -16),
            stack.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -16),
            mapView.heightAnchor.constraint(equalToConstant: 280),
            outputView.heightAnchor.constraint(greaterThanOrEqualToConstant: 180),
        ])
    }

    private func configureButton(_ button: UIButton, title: String, action: Selector) {
        var configuration = UIButton.Configuration.filled()
        configuration.title = title
        configuration.cornerStyle = .large
        button.configuration = configuration
        button.addTarget(self, action: action, for: .touchUpInside)
    }

    private func refreshPermissionStatus() {
        let status = locationManager.authorizationStatus
        statusLabel.text = "Permission: \(format(status: status))"
    }

    private func format(status: CLAuthorizationStatus) -> String {
        switch status {
        case .notDetermined:
            return "Not Determined"
        case .restricted:
            return "Restricted"
        case .denied:
            return "Denied"
        case .authorizedAlways:
            return "Authorized Always"
        case .authorizedWhenInUse:
            return "Authorized When In Use"
        @unknown default:
            return "Unknown"
        }
    }

    @objc
    private func requestPermissionTapped() {
        appendOutput("Requesting when-in-use location permission…")
        locationManager.requestWhenInUseAuthorization()
    }

    @objc
    private func nativeLocationTapped() {
        refreshPermissionStatus()
        appendOutput("Requesting native CLLocation fix…")
        locationManager.requestLocation()
    }

    @objc
    private func rustProbeTapped() {
        appendOutput("Running sys-geo Rust probe…")

        rustProbeButton.isEnabled = false

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let output: String
            if let pointer = sys_geo_ios_proof_run() {
                output = String(cString: pointer)
                sys_geo_ios_proof_string_free(pointer)
            } else {
                output = "proof-run-null"
            }

            DispatchQueue.main.async {
                self?.rustProbeButton.isEnabled = true
                self?.appendOutput(output)
                self?.applyProofOutput(output)
            }
        }
    }

    @objc
    private func clearOutputTapped() {
        outputView.text = ""
    }

    private func appendOutput(_ text: String) {
        let existing = outputView.text ?? ""
        let separator = existing.isEmpty ? "" : "\n\n"
        outputView.text = existing + separator + text
        let bottom = NSRange(location: outputView.text.count - 1, length: 1)
        outputView.scrollRangeToVisible(bottom)
    }

    private func applyProofOutput(_ output: String) {
        let lines = output.split(separator: "\n").map(String.init)
        if let permissionLine = lines.first(where: { $0.hasPrefix("proof-permission=") }) {
            statusLabel.text = "Permission: " + permissionLine.replacingOccurrences(
                of: "proof-permission=",
                with: ""
            )
        } else if let permissionLine = lines.first(where: { $0.hasPrefix("proof-request-permission=") }) {
            statusLabel.text = "Permission: " + permissionLine.replacingOccurrences(
                of: "proof-request-permission=",
                with: ""
            )
        }

        if let coordinate = parseCoordinate(from: lines, prefix: "proof-detect-ok ") ??
            parseCoordinate(from: lines, prefix: "proof-timeout-ok ")
        {
            plot(
                coordinate: coordinate,
                title: "sys-geo Rust Probe",
                subtitle: "latitude=\(coordinate.latitude) longitude=\(coordinate.longitude)"
            )
        }
    }

    private func parseCoordinate(from lines: [String], prefix: String) -> CLLocationCoordinate2D? {
        guard let line = lines.first(where: { $0.hasPrefix(prefix) }) else {
            return nil
        }

        let pieces = line
            .replacingOccurrences(of: prefix, with: "")
            .split(separator: " ")
            .map(String.init)

        var latitude: Double?
        var longitude: Double?

        for piece in pieces {
            let parts = piece.split(separator: "=", maxSplits: 1).map(String.init)
            guard parts.count == 2 else {
                continue
            }

            if parts[0] == "latitude" {
                latitude = Double(parts[1])
            } else if parts[0] == "longitude" {
                longitude = Double(parts[1])
            }
        }

        guard let latitude, let longitude else {
            return nil
        }

        let coordinate = CLLocationCoordinate2D(latitude: latitude, longitude: longitude)
        return coordinate
    }

    private func plot(coordinate: CLLocationCoordinate2D, title: String, subtitle: String) {
        guard CLLocationCoordinate2DIsValid(coordinate) else {
            appendOutput("Refused to plot invalid coordinates.")
            return
        }

        let annotation = annotation ?? MKPointAnnotation()
        annotation.coordinate = coordinate
        annotation.title = title
        annotation.subtitle = subtitle
        if self.annotation == nil {
            mapView.addAnnotation(annotation)
            self.annotation = annotation
        }

        let region = MKCoordinateRegion(
            center: coordinate,
            latitudinalMeters: 1_500,
            longitudinalMeters: 1_500
        )
        mapView.setRegion(region, animated: true)
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        refreshPermissionStatus()
        appendOutput("Authorization changed -> \(format(status: manager.authorizationStatus))")
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let location = locations.last else {
            appendOutput("Native CLLocation returned no locations.")
            return
        }

        let coordinate = location.coordinate
        let description =
            "Native CLLocation -> latitude=\(coordinate.latitude) longitude=\(coordinate.longitude)"
        appendOutput(description)
        plot(coordinate: coordinate, title: "Native CLLocation", subtitle: description)
    }

    func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
        appendOutput("Native CLLocation failed -> \(error.localizedDescription)")
    }
}

final class ManualSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let windowScene = scene as? UIWindowScene else {
            return
        }

        let window = UIWindow(windowScene: windowScene)
        let controller = ManualGeoViewController()
        window.rootViewController = UINavigationController(rootViewController: controller)
        window.makeKeyAndVisible()
        self.window = window
    }
}

final class ManualAppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        configurationForConnecting connectingSceneSession: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let configuration = UISceneConfiguration(
            name: "sys-geo-manual",
            sessionRole: connectingSceneSession.role
        )
        configuration.delegateClass = ManualSceneDelegate.self
        return configuration
    }
}

_ = autoreleasepool {
    UIApplicationMain(
        CommandLine.argc,
        CommandLine.unsafeArgv,
        nil,
        NSStringFromClass(ManualAppDelegate.self)
    )
}
