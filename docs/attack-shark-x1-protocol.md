# Attack Shark X1 protocol (decoded from a hidapi trace, 2.4 GHz dongle)

Devices: dongle `1D57:FA60`, cable `1D57:2111`, Bluetooth `045E:00B1` (not decoded).
Interface 2 has two collections that Windows reports as empty: usage page `0x0A` (input) and `0x0B` (feature).

| What | How |
|---|---|
| Read block `id` (len bytes) | feature SET `A0 id len 00 01 00 00 00`; feature GET `A0` until byte1 = 01; feature GET `id` |
| Write block | feature SET of the full block; ack on input: `03 B1 50 00 id` |
| Battery | input `03 B1 40 flag percent`, every ~2 s |
| Checksum (04, 08) | 16-bit big-endian sum of bytes `3..` , stored in the last two bytes (04: bytes 50-51) |

Block `04` (56 bytes, DPI): bytes 8..13 = six stages, `dpi/50 - 1`; bytes 25..42 = six RGB colours;
byte 5 = `3F` (stage mask, presumed); other bytes unknown and passed through untouched.
Values above 12800 DPI need more bits (bytes 14..20 are zero so far): not written.

Block `06` (9 bytes, report rate): `06 09 01 v ~v 00 00 00 00`, `v` = 01 (1000 Hz), 02 (500 Hz).

Block `08` (59 bytes, buttons): `08 3B 01` + 18 entries of 3 bytes + checksum. The 6th entry changed
(`05` -> `06` -> `07` -> `15`) while remapping a button; meaning of codes not decoded yet.
Block `05` (15 bytes) is read at start-up; meaning unknown.

The cable log was empty: the original software did not open anything with the cable connected.
