# Local changes to ddc-macos 0.2.2

Source: https://crates.io/crates/ddc-macos/0.2.2
Upstream: https://github.com/haimgel/ddc-macos-rs
Copyright and MIT license are retained in LICENSE.

- Own IOAVService references with core-foundation's CFType. This releases
  selected services on handle drop and rejected services during enumeration.
- Pass a mutable output pointer to IOAVServiceReadI2C.
- Correct Intel send/reply pointers to address byte buffers instead of Rust
  slice metadata, return the actual read buffer, and reject reads when no
  supported reply transaction type is found.
- Honor Intel's returned reply length and reject oversized or truncated packets
  before decoding their headers.
- Guard null CoreDisplay dictionaries when displays disappear during hotplug,
  and release the registry parent acquired while selecting an ARM I2C address.
- Release the registry root after creating its iterator (including error paths),
  and reject null registry property/matching dictionaries before wrapping them.

The transport uses private CoreDisplay / IOAVService APIs and is therefore
subject to macOS changes. It enumerates active displays; mirrored secondary
displays can be absent. Device testing is still required for each connection.
