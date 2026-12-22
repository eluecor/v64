use std::env;
use std::fs;
use std::process;

fn main() {
    let mut mem_mb: u32 = 128;
    let mut cpus: u32 = 1;
    let mut bios_path: Option<String> = None;
    let mut uefi_path: Option<String> = None;
    let mut disk_path: Option<String> = None;
    let mut max_batches: u64 = 10_000;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mem-mb" => {
                if let Some(v) = args.next() {
                    mem_mb = v.parse().unwrap_or(128);
                }
            },
            "--cpus" => {
                if let Some(v) = args.next() {
                    cpus = v.parse().unwrap_or(1);
                }
            },
            "--bios" => {
                bios_path = args.next();
            },
            "--uefi" => {
                uefi_path = args.next();
            },
            "--disk" => {
                disk_path = args.next();
            },
            "--batches" => {
                if let Some(v) = args.next() {
                    max_batches = v.parse().unwrap_or(10_000);
                }
            },
            _ => {
                eprintln!("Unknown argument: {}", arg);
                process::exit(1);
            },
        }
    }

    unsafe {
        v86::native_host::init();
        let mem_bytes = mem_mb.saturating_mul(1024 * 1024);
        v86::cpu::memory::allocate_memory(mem_bytes);
        let mem_ptr = v86::cpu::memory::mem8;
        *v86::cpu::global_pointers::memory_size = mem_bytes;
        v86::cpu::smp::set_smp_cpus(cpus);

        if let Some(path) = disk_path {
            if let Err(e) = v86::native_host::attach_disk_image(&path) {
                eprintln!("Failed to attach disk {}: {}", path, e);
                process::exit(1);
            }
        }

        if let Some(path) = bios_path {
            let data = fs::read(&path).unwrap_or_else(|e| {
                eprintln!("Failed to read BIOS {}: {}", path, e);
                process::exit(1);
            });
            let copy_len = data.len().min(mem_bytes as usize);
            let load_off = (0x10_0000usize).saturating_sub(copy_len);
            std::ptr::copy_nonoverlapping(data.as_ptr(), mem_ptr.add(load_off), copy_len);
        }

        if let Some(path) = uefi_path {
            let data = fs::read(&path).unwrap_or_else(|e| {
                eprintln!("Failed to read UEFI {}: {}", path, e);
                process::exit(1);
            });
            let top = data.len().min(0x2_0000);
            std::ptr::copy_nonoverlapping(
                data[data.len() - top..].as_ptr(),
                mem_ptr.add(0x10_0000 - top),
                top,
            );
            v86::native_host::attach_uefi_pflash(data);
        }

        v86::cpu::cpu::reset_cpu();
        let _ = v86::cpu::smp::smp_install_acpi_tables(0x000E_0000, 0x000E_1000, 0xE000_0000);
        for _ in 0..max_batches {
            v86::cpu::cpu::do_many_cycles_native();
            if *v86::cpu::global_pointers::in_hlt && !v86::cpu::smp::has_online_aps() {
                break;
            }
        }
    }
}
