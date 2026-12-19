# Third-party notices

* **liquidctl** (GPL-3.0-or-later, https://github.com/liquidctl/liquidctl): the USB HID protocol of the
  NZXT Smart Device V2 (report layouts, lighting mode table) was taken from its `SmartDevice2` driver and
  every packet is checked byte-for-byte against it in `tests/fixtures/golden_packets.json`.
  Because of this, CamLite is released under GPL-3.0-or-later as well.
* **PawnIO** (driver GPL-2.0 with exceptions; modules LGPL-2.1-or-later, https://github.com/namazso/PawnIO):
  used at runtime for reading the AMD Ryzen temperature. The driver is NOT part of this project (install it
  from https://pawnio.eu). `assets/pawnio/AMDFamily17.bin` is the signed module from the official PawnIO.Modules
  release 0.2.11 (LGPL-2.1-or-later, license text in `assets/pawnio/COPYING`), embedded in the executable.
  Its Windows interface (device path, IOCTL codes, `ioctl_read_smn`, Tctl/CCD register decoding) follows
  LibreHardwareMonitor (MPL-2.0, https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), where the
  signed module was obtained.
* Rust crates: serde, serde_json, anyhow, libloading, ctrlc, hidapi (see Cargo.lock for versions and licenses).
