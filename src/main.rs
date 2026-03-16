use std::io::{self, Read};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use clap::Parser;

#[derive(PartialEq)]
enum PidShutdownType {
    Term,
    Kill,
}

const INVALID_PID: i32 = -1;

trait PidController {
    fn new() -> Self;
    fn attach(&mut self, pid: i32) -> bool;
    fn detach(&mut self);
    fn test(&self) -> bool;
    fn shutdown(&mut self, shutdown_type: PidShutdownType) -> std::io::Result<()>;
    fn id(&self) -> i32;
}

#[cfg(target_family = "unix")]
struct UnixPidController {
    pid: i32,
}

impl PidController for UnixPidController {
    fn new() -> Self {
        UnixPidController { pid: INVALID_PID }
    }

    fn attach(&mut self, pid: i32) -> bool {
        let current_pid = self.pid;

        self.pid = pid;
        if self.test() {
            return true;
        } else {
            self.pid = current_pid;
        }

        false
    }

    fn detach(&mut self) {
        self.pid = INVALID_PID;
    }

    fn test(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            std::path::Path::new(&format!("/proc/{}", self.pid)).exists()
        }

        #[cfg(target_os = "macos")]
        {
            unsafe {
                let result = libc::kill(self.pid, 0);
                result == 0
            }
        }

        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            unsafe {
                let result = libc::kill(self.pid, 0);
                result == 0
            }
        }
    }

    fn shutdown(&mut self, shutdown_type: PidShutdownType) -> std::io::Result<()> {
        unsafe {
            if libc::kill(
                self.pid,
                if shutdown_type == PidShutdownType::Kill {
                    9
                } else {
                    15
                },
            ) == 0
            {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        }
    }

    fn id(&self) -> i32 {
        return if self.test() { self.pid } else { INVALID_PID };
    }
}

#[cfg(target_family = "unix")]
use UnixPidController as DefaultPidController;

/// A watchdog for process monitoring
#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// PID of the parent process
    #[arg(short, long, default_value_t = INVALID_PID)]
    pid: i32,

    /// Heartbeat timeout (in seconds)
    #[arg(short, long, default_value_t = 5)]
    timeout: u64,

    /// Action after timeout (kill, term, custom)
    #[arg(short, long)]
    action: String,

    /// Scriptpath for the custom action
    #[arg(long)]
    script: Option<String>,

    /// Script command line arguments
    #[arg(long)]
    args: Vec<String>,

    /// Heartbeat check interval (in milliseconds)
    #[arg(long, default_value_t = 100)]
    check_interval: u64,

    /// Verbose mode
    #[arg(long)]
    verbose: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();

    let target_pid = args.pid;

    if target_pid <= 0 {
        eprintln!("Error: Invalid PID");
        return ExitCode::FAILURE;
    }

    if args.verbose {
        println!(
            "Watchdog started, monitoring PID: {}, timeout: {}s",
            target_pid, args.timeout
        );
        println!("Platform: {}", std::env::consts::OS);
    }

    let heartbeat = Arc::new(AtomicBool::new(false));
    let monitor = Arc::new(AtomicBool::new(true));
    let heartbeat_clone = heartbeat.clone();
    let monitor_clone = monitor.clone();

    let _ = thread::spawn(move || {
        let mut buffer = [0u8; 1024];
        let stdin = io::stdin();
        let mut handle = stdin.lock();

        while monitor_clone.load(Ordering::SeqCst) && handle.read(&mut buffer).is_ok() {
            heartbeat_clone.store(true, Ordering::SeqCst);
            let slice: &str = str::from_utf8(&buffer).expect("");
            if slice.contains("hb") {
                if args.verbose {
                    eprintln!("Heartbeat received");
                }
            } else if slice.contains("sd") {
                if args.verbose {
                    eprintln!("Shutdown received. Now I'm going to exit too");
                }
                monitor_clone.store(false, Ordering::SeqCst);
                break;
            } else {
                if args.verbose {
                    eprintln!("Warning: Unknown data received from stdin: {}", slice);
                }
            }
        }
    });

    let check_interval = Duration::from_millis(args.check_interval);
    let timeout_duration = Duration::from_secs(args.timeout);
    let mut last_heartbeat = Instant::now();
    let mut pid_controller = DefaultPidController::new();
    if !pid_controller.attach(target_pid) {
        eprintln!("Error: Could not attach to the PID");
        return ExitCode::from(2);
    }

    while monitor.load(Ordering::SeqCst) {
        thread::sleep(check_interval);

        if heartbeat.load(Ordering::SeqCst) {
            last_heartbeat = Instant::now();
            heartbeat.store(false, Ordering::SeqCst);
        }

        if last_heartbeat.elapsed() > timeout_duration {
            if !pid_controller.test() {
                if args.verbose {
                    println!("Process {} is dead", pid_controller.id());
                }

                // We can check if the action is `custom` and run it if the process is dead
                if args.action.as_str() == "custom" {
                    trigger_action(&args, &mut pid_controller);
                }

                break;
            }

            if args.verbose {
                println!("Heartbeat timeout for PID {}", pid_controller.id());
            }
            trigger_action(&args, &mut pid_controller);
            break;
        }
    }

    monitor.store(false, Ordering::SeqCst);

    pid_controller.detach();
    ExitCode::SUCCESS
}

fn trigger_action(args: &Args, pid_controller: &mut impl PidController) {
    match args.action.as_str() {
        "kill" => {
            if args.verbose {
                println!("Killing process {}", pid_controller.id());
            }
            if let Err(e) = pid_controller.shutdown(PidShutdownType::Kill) {
                eprintln!("Failed to kill process: {}", e);
            }
        }
        "term" => {
            if args.verbose {
                println!("Terminating process {}", pid_controller.id());
            }
            if let Err(e) = pid_controller.shutdown(PidShutdownType::Term) {
                eprintln!("Failed to terminate process: {}", e);
            }
        }
        "custom" => {
            if let Some(script) = &args.script {
                if args.verbose {
                    println!(
                        "Running custom script: {} for PID {}",
                        script,
                        pid_controller.id()
                    );
                }
                let _ = std::process::Command::new(script).args(&args.args);
            }
        }
        _ => {
            eprintln!("Unknown action: {}", args.action);
        }
    }
}
