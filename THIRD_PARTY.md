# Third-party notices

* **liquidctl** (GPL-3.0-or-later, https://github.com/liquidctl/liquidctl): the USB HID protocol of the
  NZXT Smart Device V2 (report layouts, lighting mode table) was taken from its `SmartDevice2` driver and
  every packet is checked byte-for-byte against it in `tests/fixtures/golden_packets.json`.
  Because of this, CamLite is released under GPL-3.0-or-later as well.
* **PawnIO** (driver GPL-2.0 with exceptions; modules LGPL-2.1-or-later, https://github.com/namazso/PawnIO):
  used at runtime for reading the AMD Ryzen temperature. The driver and `AMDFamily17.bin` are NOT part of
  this source code; if the CI package includes the module, it is redistributed under its LGPL license.
* Rust crates: serde, serde_json, anyhow, libloading, ctrlc, hidapi (see Cargo.lock for versions and licenses).
