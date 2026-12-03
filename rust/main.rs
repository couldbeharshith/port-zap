#[cfg(not(all(windows, target_arch = "x86_64")))]
compile_error!("Port Zap currently supports Windows x64.");

fn main() {
    println!("Port Zap for Windows x64");
}
