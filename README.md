# esb-fhss

This is an **extension** of the **unofficial** implementation of Nordic's Enhanced ShockBurst communication protocol, adding support for **Frequency Hopping Spread Spectrum (FHSS)**.

[Documentation](https://docs.rs/esb)

Usage examples for ESB and found at the [esb demos repository](https://github.com/thalesfragoso/esb-demos).
Usage examples for FHSS can be found a the [fhss demos repository](https://vesuvio-git.neteq.ltu.se/simlar-0/esb)

Enhanced ShockBurst is a trademark of Nordic Semiconductor ASA.

## FHSS Features

- **Frequency Hopping**: Adds dynamic channel hopping for robust communication in noisy environments.
- **Sync Channel Handling**: Automatically return to a sync channel for resynchronization when necessary.
- **PRX and PTX Roles**:
  - **PRX**: Uses timers for hop timing and sync recovery.
  - **PTX**: Dynamically adjusts channels based on acknowledgment status.
- **Power saving**: Optional feature which turns of the PRX radio until a pre-listen window prior to the expected transmission interval.

## Protocol
![Protocol Workflow](protocol.png)

The FHSS extension operates by dividing communication into distinct phases: **Synchronization**, **Successful Communication**, and **Failure Recovery**.

- **Synchronization Phase**: During initialization or when a failure occurs, PTX and PRX return to a shared sync channel to establish alignment.
- **Successful Phase**: PTX transmits packets, and PRX listens and acknowledges each packet. Both devices dynamically hop to the next channel after each successful packet transmission.
- **Failed Phase**: If PTX does not receive an acknowledgment after the maximum retries, it hops back to the sync channel for resynchronization. Similarly, PRX will hop back to the sync channel if no packets are received within a specified timeout period.

Additionally, PRX employs power-saving by turning off its radio between expected transmission intervals, only waking up for a pre-listen window before expected activity.


## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
