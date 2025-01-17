# esb-fhss

This is an **extension** of the **unofficial** implementation of Nordic's Enhanced ShockBurst communication protocol, adding support for **Frequency Hopping Spread Spectrum (FHSS)**.

[ESB documentation](https://docs.rs/esb)

Usage examples for ESB and found at the [esb demos repository](https://github.com/thalesfragoso/esb-demos).
Usage examples for FHSS can be found a the [fhss demos repository](https://vesuvio-git.neteq.ltu.se/simlar-0/esb-fhss)

Enhanced ShockBurst is a trademark of Nordic Semiconductor ASA.

## FHSS Features

- **Frequency Hopping**: Adds dynamic channel hopping for robust communication in noisy environments.
- **Sync Channel Handling**: Automatically return to a sync channel for resynchronization when necessary.
- **PRX and PTX Roles**:
  - **PRX**: Uses timers for hop timing and sync recovery.
  - **PTX**: Dynamically adjusts channels based on acknowledgment status.
- **Power saving**: Optional feature which turns off the PRX radio until a pre-listen window prior to the expected transmission interval.
- **Xor Shift PRNG**: Generates the hopping pattern using a lightweight, fast pseudo-random number generator.
- **High Frequency Timers**: Uses the timers already used by the ESB protocol for precise and synchronized hopping intervals.

## Usage

The FHSS extension is designed to provide an identical user experience to the existing ESB implementation while introducing additional flexibility through user-defined settings:

### Common Settings, needs to be agreed upon between PTX and PRX
- **Transmission Interval**: The interval between transmissions.
- **Retransmit Delay**: The delay between retransmission attempts.
- **Maximal Transmission Attempts**: The maximum number of retransmission attempts before transitioning to the sync channel.
- **Seed for PRNG**: The seed for the pseudo-random number generator used to derive the hopping pattern.

### PRX-Only Settings
- **Power Saving**: Option to turn off the PRX radio between transmission intervals to save power.
- **Pre-Listen Window**: The time window before the expected transmission interval during which PRX wakes up to listen for incoming packets.
- **Sync Timeout**: The timeout duration after which PRX hops back to the sync channel if no packets are received.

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
