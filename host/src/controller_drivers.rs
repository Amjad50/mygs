//! Whether the running kernel can still give a virtual controller its driver. Arch removes the
//! modules of the running kernel with a system update, so until the restart nothing more loads.
use myinput::EmulatorKind;
use std::path::Path;

/// False only when the driver of `kind` is neither loaded nor loadable.
pub fn available(kind: EmulatorKind) -> bool {
    available_in(Path::new("/"), kind)
}

/// The running kernel's modules are gone, so the computer needs a restart.
pub fn restart_needed() -> bool {
    modules_gone(Path::new("/"))
}

/// The kind a seat gets: `kind`, or an Xbox 360 pad, which needs no driver of its own.
pub fn playable(kind: EmulatorKind) -> EmulatorKind {
    match available(kind) {
        true => kind,
        false => EmulatorKind::Xbox360,
    }
}

/// `myinput::raw_family::raw_refused`, and a pad whose driver cannot load plays typed too.
pub fn raw_refused(
    plan: &[String],
    forced: Option<EmulatorKind>,
    supported: &[EmulatorKind],
    offer: &myinput::DualSenseHidOffer,
) -> bool {
    myinput::raw_family::raw_refused(plan, forced, supported, offer)
        // Every raw pad is one of Sony's.
        || !available(EmulatorKind::Dualsense)
}

fn available_in(root: &Path, kind: EmulatorKind) -> bool {
    let driver = match kind {
        EmulatorKind::Xbox => "microsoft",
        EmulatorKind::Dualsense | EmulatorKind::DualsenseEdge | EmulatorKind::Dualshock4 => {
            "playstation"
        }
        EmulatorKind::SwitchPro => "nintendo",
        EmulatorKind::Plain | EmulatorKind::Xbox360 => return true,
    };
    // Such a pad is made through `uhid`, which is a module as well.
    let loaded = root.join("sys/bus/hid/drivers").join(driver).exists()
        && root.join("sys/class/misc/uhid").exists();
    loaded || !modules_gone(root)
}

/// The modules folder holds another kernel, and not the running one. A system without modules
/// there, such as a container, does not tell: not gone.
fn modules_gone(root: &Path) -> bool {
    let modules = root.join("lib/modules");
    let Ok(release) = std::fs::read_to_string(root.join("proc/sys/kernel/osrelease")) else {
        return false;
    };
    let whole = |kernel: &Path| kernel.join("kernel").is_dir();
    !whole(&modules.join(release.trim()))
        && std::fs::read_dir(&modules)
            .is_ok_and(|kernels| kernels.flatten().any(|kernel| whole(&kernel.path())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, write};

    #[test]
    fn a_driver_is_missing_only_after_an_update_took_the_running_kernels_modules() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(available_in(root, EmulatorKind::Xbox), "nothing is known");
        create_dir_all(root.join("proc/sys/kernel")).unwrap();
        write(root.join("proc/sys/kernel/osrelease"), "7.4.0-5\n").unwrap();
        assert!(!modules_gone(root), "no modules folder at all");
        create_dir_all(root.join("lib/modules")).unwrap();
        assert!(!modules_gone(root), "an empty one");
        create_dir_all(root.join("lib/modules/7.4.0-5/kernel")).unwrap();
        assert!(available_in(root, EmulatorKind::Xbox));

        std::fs::rename(
            root.join("lib/modules/7.4.0-5"),
            root.join("lib/modules/7.4.0-6"),
        )
        .unwrap();
        assert!(modules_gone(root));
        // Files a package manager does not own can stay in the old folder.
        create_dir_all(root.join("lib/modules/7.4.0-5/updates")).unwrap();
        for kind in [
            EmulatorKind::Xbox,
            EmulatorKind::Dualsense,
            EmulatorKind::DualsenseEdge,
            EmulatorKind::Dualshock4,
            EmulatorKind::SwitchPro,
        ] {
            assert!(!available_in(root, kind), "{kind:?}");
        }
        assert!(available_in(root, EmulatorKind::Xbox360));
        create_dir_all(root.join("sys/bus/hid/drivers/microsoft")).unwrap();
        assert!(!available_in(root, EmulatorKind::Xbox), "uhid is not");
        create_dir_all(root.join("sys/class/misc/uhid")).unwrap();
        assert!(available_in(root, EmulatorKind::Xbox), "still loaded");
        assert!(!available_in(root, EmulatorKind::Dualsense));
    }
}
