//! Every forbidden API once. The test `forbidden_apis` runs Clippy on this file
//! with the `clippy.toml` of each crate; Cargo does not compile it otherwise.
//!
//! The modules are the groups that a crate forbids or permits as a whole. A
//! line marked with `//~` must be reported, one with `//~ unix` or
//! `//~ windows` only on that platform.
#![allow(dead_code, deprecated, unused)]

mod file_system {
    use std::path::Path;

    type A = std::fs::DirBuilder; //~
    type B = std::fs::File; //~
    type C = std::fs::FileTimes; //~
    type D = std::fs::OpenOptions; //~

    fn functions(path: &Path, permissions: std::fs::Permissions) {
        let _ = std::fs::canonicalize(path); //~
        let _ = std::fs::copy(path, path); //~
        let _ = std::fs::create_dir(path); //~
        let _ = std::fs::create_dir_all(path); //~
        let _ = std::fs::exists(path); //~
        let _ = std::fs::hard_link(path, path); //~
        let _ = std::fs::metadata(path); //~
        let _ = std::fs::read(path); //~
        let _ = std::fs::read_dir(path); //~
        let _ = std::fs::read_link(path); //~
        let _ = std::fs::read_to_string(path); //~
        let _ = std::fs::remove_dir(path); //~
        let _ = std::fs::remove_dir_all(path); //~
        let _ = std::fs::remove_file(path); //~
        let _ = std::fs::rename(path, path); //~
        let _ = std::fs::set_permissions(path, permissions); //~
        let _ = std::fs::soft_link(path, path); //~
        let _ = std::fs::symlink_metadata(path); //~
        let _ = std::fs::write(path, ""); //~
    }

    fn methods(path: &std::path::PathBuf) {
        let _ = path.canonicalize(); //~
        let _ = path.exists(); //~
        let _ = path.is_dir(); //~
        let _ = path.is_file(); //~
        let _ = path.is_symlink(); //~
        let _ = path.metadata(); //~
        let _ = path.read_dir(); //~
        let _ = path.read_link(); //~
        let _ = path.symlink_metadata(); //~
        let _ = path.try_exists(); //~
    }

    // An alias and a function used as a value do not hide the API.
    fn indirect(path: &Path) {
        use std::fs as disk;
        let _ = disk::read(path); //~
        let _ = Some(path).map(Path::exists); //~
    }

    #[cfg(unix)]
    fn unix(path: &Path) {
        let _ = std::os::unix::fs::chown(path, None, None); //~ unix
        let _ = std::os::unix::fs::chroot(path); //~ unix
        let _ = std::os::unix::fs::lchown(path, None, None); //~ unix
        let _ = std::os::unix::fs::symlink(path, path); //~ unix
    }

    #[cfg(windows)]
    fn windows(path: &Path) {
        let _ = std::os::windows::fs::symlink_dir(path, path); //~ windows
        let _ = std::os::windows::fs::symlink_file(path, path); //~ windows
    }
}

mod listening {
    type A = std::net::TcpListener; //~
    type B = std::net::UdpSocket; //~

    fn bind() {
        let _ = std::net::TcpListener::bind("127.0.0.1:0"); //~
    }

    #[cfg(unix)]
    type C = std::os::unix::net::UnixDatagram; //~ unix
    #[cfg(unix)]
    type D = std::os::unix::net::UnixListener; //~ unix
}

mod listening_with_tokio {
    type A = tokio::net::TcpListener; //~
    type B = tokio::net::TcpSocket; //~
    type C = tokio::net::UdpSocket; //~

    #[cfg(unix)]
    type D = tokio::net::UnixDatagram; //~ unix
    #[cfg(unix)]
    type E = tokio::net::UnixListener; //~ unix
    #[cfg(unix)]
    type F = tokio::net::UnixSocket; //~ unix
}

mod listening_with_lsp_server {
    fn sockets() {
        let _ = lsp_server::Connection::connect("127.0.0.1:1"); //~
        let _ = lsp_server::Connection::listen("127.0.0.1:0"); //~
    }
}

mod connecting {
    use std::net::ToSocketAddrs;

    type A = std::net::TcpStream; //~

    fn resolve() {
        let _ = "example.org:80".to_socket_addrs(); //~
    }

    #[cfg(unix)]
    type B = std::os::unix::net::UnixStream; //~ unix
}

mod clock {
    type A = std::time::Instant; //~
    type B = std::time::SystemTime; //~

    fn now() {
        let _ = std::time::SystemTime::now(); //~
        let _ = std::time::UNIX_EPOCH.elapsed(); //~
    }
}

mod environment {
    fn functions() {
        let _ = std::env::args(); //~
        let _ = std::env::args_os(); //~
        let _ = std::env::current_dir(); //~
        let _ = std::env::current_exe(); //~
        let _ = std::env::home_dir(); //~
        let _ = std::env::set_current_dir(""); //~
        let _ = std::env::temp_dir(); //~
        let _ = std::env::var(""); //~
        let _ = std::env::var_os(""); //~
        let _ = std::env::vars(); //~
        let _ = std::env::vars_os(); //~
        let _ = std::path::absolute(""); //~
        unsafe { std::env::remove_var("") }; //~
        unsafe { std::env::set_var("", "") }; //~
    }
}

mod processes {
    type A = std::process::Command; //~

    fn functions(end: bool) {
        let _ = std::process::id(); //~
        if end {
            std::process::abort(); //~
        }
        std::process::exit(0); //~
    }
}

mod standard_input {
    fn functions() {
        let _ = std::io::stdin(); //~
    }
}

mod standard_output {
    fn functions() {
        let _ = std::io::stdout(); //~
        print!(""); //~
        println!(); //~
    }
}

mod standard_error {
    fn functions() {
        let _ = std::io::stderr(); //~
        let _ = dbg!(0); //~
        eprint!(""); //~
        eprintln!(); //~
    }
}
