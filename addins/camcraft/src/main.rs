fn main() -> std::process::ExitCode {
    // `serve` comes first: the host waits for the handshake, and CamCraft starts only on the first command.
    match camcraft_addin::app::build().serve() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("camcraft-addin: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
