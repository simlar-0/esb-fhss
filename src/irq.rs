use crate::{
    app::Addresses,
    payload::{EsbHeader, PayloadR, PayloadW},
    peripherals::{EsbRadio, EsbTimer, Interrupt, RxPayloadState, NVIC},
    rng::Rng,
    Config, Error, RAMP_UP_TIME
};
use bbqueue::{
    framed::{FrameConsumer, FrameProducer},
    ArrayLength,
};
use core::{
    marker::PhantomData, sync::atomic::{AtomicBool, Ordering}
};

/// Type to represent the driver in the disabled mode
pub struct Disabled;

/// The current state of the radio when in PTX mode
#[derive(PartialEq, Copy, Clone, Debug)]
pub enum StatePTX {
    /// The radio is idle in PTX mode
    IdleTx,
    /// ESB on PTX state transmitting.
    TransmitterTx,
    TransmitterTxNoAck,
    /// ESB on PTX state waiting for ack.
    TransmitterWaitAck,
    /// ESB on PTX state waiting for the retransmit timeout.
    TransmitterWaitRetransmit,
    /// Hopping to the next channel
    HopChannel,
    /// Hopping to the sync channel
    HopSyncChannel,
}

/// The current state of the radio when in PRX mode
#[derive(PartialEq, Copy, Clone, Debug)]
pub enum StatePRX {
    /// The radio is idle in PRX mode
    IdleRx,
    /// ESB in the PRX state listening for packets
    Receiver,
    /// Transmitting the acknowledgement
    TransmittingAck,
    /// Transmitting the acknowledgement for a repeated packet
    TransmittingRepeatedAck,
    /// Hopping to the next channel
    HopChannel,
    /// Hopping to the sync channel
    HopSyncChannel,
}

pub struct IrqTimer<T: EsbTimer> {
    /// Flag to determine if the timer caused the interrupt
    pub(crate) timer_flag: &'static AtomicBool,
    /// Flag to determine if the hop timer caused the interrupt
    pub(crate) hop_flag: &'static AtomicBool,
    /// Flag to determine if the sync timer caused the interrupt
    pub(crate) sync_flag: &'static AtomicBool,
    pub(crate) _timer: PhantomData<T>,
}

impl<T: EsbTimer> IrqTimer<T> {
    /// Must be called inside the timer interrupt handler.
    pub fn timer_interrupt(&mut self) {
        // Check which event triggered the timer
        let retransmit_event = T::is_retransmit_pending();
        let ack_timeout_event = T::is_ack_pending();
        let hop_event = ack_timeout_event;
        let sync_event = retransmit_event;

        if retransmit_event {
            T::clear_interrupt_retransmit();
        }
        // Retransmit might have been triggered just after ack, check and clear ack too
        if ack_timeout_event {
            T::clear_interrupt_ack();
        }

        if hop_event {
            // Do not need to clear, it has been cleared above
            self.hop_flag.store(true, Ordering::Release);
        }

        if sync_event {
            // Do not need to clear, it has been cleared above
            self.sync_flag.store(true, Ordering::Release);
        }
        self.timer_flag.store(true, Ordering::Release);
        NVIC::pend(Interrupt::RADIO);
    }
}

/// This is the primary RADIO-interrupt-side interface.
///
/// It is intended to be used inside of the `RADIO` interrupt,
/// and allows for sending or receiving frames from the Application
/// hardware.
pub struct EsbIrq<OutgoingLen, IncomingLen, Timer, STATE>
where
    OutgoingLen: ArrayLength<u8>,
    IncomingLen: ArrayLength<u8>,
    Timer: EsbTimer,
{
    /// Producer to send incoming frames FROM the radio, TO the application
    pub(crate) prod_to_app: FrameProducer<'static, IncomingLen>,

    /// Consumer to receive outgoing frames TO the radio, FROM the application
    pub(crate) cons_from_app: FrameConsumer<'static, OutgoingLen>,

    /// Peripheral timer, use for ACK and other timeouts
    pub(crate) timer: Timer,

    /// Wrapping structure of the nRF RADIO peripheral
    pub(crate) radio: EsbRadio<OutgoingLen, IncomingLen>,

    /// Current state of the Radio/IRQ task
    pub(crate) state: STATE,

    /// The assigned addresses of the ESB radio an pipes
    pub(crate) addresses: Addresses,

    /// The number of attempts to send the current packet
    pub(crate) attempts: u8,

    /// Flag to determine if the timer caused the interrupt
    pub(crate) timer_flag: &'static AtomicBool,

    /// Flag to determine if the hop timer caused the interrupt
    pub(crate) hop_or_listen_flag: &'static AtomicBool,

    /// Flag to determine if the sync timer caused the interrupt
    pub(crate) sync_flag: &'static AtomicBool,

    /// Protocol configuration
    pub(crate) config: Config,

    // Randomg number generator used for generating the next hop channel
    pub(crate) rng: Rng,
}

struct Events {
    disabled: bool,
    timer: bool,
}

impl<OutgoingLen, IncomingLen, Timer, STATE> EsbIrq<OutgoingLen, IncomingLen, Timer, STATE>
where
    OutgoingLen: ArrayLength<u8>,
    IncomingLen: ArrayLength<u8>,
    Timer: EsbTimer,
{
    /// Puts the driver in the disabled state
    pub fn into_disabled(mut self) -> EsbIrq<OutgoingLen, IncomingLen, Timer, Disabled> {
        // Put the radio in a known state
        self.radio.stop(true);
        Timer::clear_interrupt_retransmit();
        Timer::clear_interrupt_ack();
        let _ = self.check_and_clear_flags();

        EsbIrq {
            prod_to_app: self.prod_to_app,
            cons_from_app: self.cons_from_app,
            timer: self.timer,
            radio: self.radio,
            state: Disabled,
            addresses: self.addresses,
            attempts: 0,
            timer_flag: self.timer_flag,
            hop_or_listen_flag: self.hop_or_listen_flag,
            sync_flag: self.sync_flag,
            config: self.config,
            rng: self.rng,
        }
    }

    fn check_and_clear_flags(&mut self) -> Events {
        let evts = Events {
            disabled: self.radio.check_disabled_event(),
            timer: self.timer_flag.load(Ordering::Acquire),
        };

        if evts.disabled {
            self.radio.clear_disabled_event();
        }
        if evts.timer {
            self.timer_flag.store(false, Ordering::Release);
        }

        // TODO: Try to remove this, probably not necessary
        NVIC::unpend(Interrupt::RADIO);

        evts
    }

    pub(crate) fn hop_channel(&mut self) -> Result<(), Error>{
        let next_channel = self.rng.next(self.addresses.rf_channel_map.len() as u8);
        if self.radio.set_rf_channel(self.addresses.rf_channel_map[next_channel as usize]).is_ok(){
            Ok(())
        } else {
            Err(Error::RadioBusy)
        }
    }

    pub(crate) fn hop_to_sync_channel(&mut self) -> Result<(), Error>{
        if self.radio.set_rf_channel(self.addresses.rf_sync_channel).is_ok(){
            // Reset the RNG seed
            self.rng.reset(self.config.seed);
            Ok(())
        } else {
            Err(Error::RadioBusy)
        }
    }

    pub fn get_radio_state(&self) -> u8 {
        self.radio.get_radio_state()
    }

    pub fn get_rf_channel(&self) -> u8 {
        self.radio.current_rf_channel()
    }
}

impl<OutgoingLen, IncomingLen, Timer> EsbIrq<OutgoingLen, IncomingLen, Timer, Disabled>
where
    OutgoingLen: ArrayLength<u8>,
    IncomingLen: ArrayLength<u8>,
    Timer: EsbTimer,
{
    /// Puts the driver in the PTX mode
    pub fn into_ptx(self) -> EsbIrq<OutgoingLen, IncomingLen, Timer, StatePTX> {
        EsbIrq {
            prod_to_app: self.prod_to_app,
            cons_from_app: self.cons_from_app,
            timer: self.timer,
            radio: self.radio,
            state: StatePTX::IdleTx,
            addresses: self.addresses,
            attempts: 0,
            timer_flag: self.timer_flag,
            hop_or_listen_flag: self.hop_or_listen_flag,
            sync_flag: self.sync_flag,
            config: self.config,
            rng: self.rng,
        }
    }

    /// Puts the driver in the PRX mode in a idle state, the user must call
    /// [start_receiving](struct.EsbIrq.html#method.start_receiving) to enable the radio for receiving
    pub fn into_prx(self) -> EsbIrq<OutgoingLen, IncomingLen, Timer, StatePRX> {
        
        self.sync_flag.store(true, Ordering::Release);
        EsbIrq {
            prod_to_app: self.prod_to_app,
            cons_from_app: self.cons_from_app,
            timer: self.timer,
            radio: self.radio,
            state: StatePRX::IdleRx,
            addresses: self.addresses,
            attempts: 0,
            timer_flag: self.timer_flag,
            hop_or_listen_flag: self.hop_or_listen_flag,
            sync_flag: self.sync_flag,
            config: self.config,
            rng: self.rng,
        }
    }
}

impl<OutgoingLen, IncomingLen, Timer> EsbIrq<OutgoingLen, IncomingLen, Timer, StatePTX>
where
    OutgoingLen: ArrayLength<u8>,
    IncomingLen: ArrayLength<u8>,
    Timer: EsbTimer,
{
    /// Must be called inside the radio interrupt handler
    pub fn radio_interrupt(&mut self) -> Result<(StatePTX, StatePTX, u8), Error> {
        let Events { disabled, timer } = self.check_and_clear_flags();

        // We only trigger the interrupt in these three events, if we didn't trigger it then the
        // user did.
        let user_event = !disabled && !timer;
        let initial_state = self.state;

        // If we reach this point something went wrong, we must resynchronize
        if user_event && self.state != StatePTX::IdleTx {
            self.radio.stop(true);
            self.radio.prepare_for_hop();
            self.state = StatePTX::HopSyncChannel;

            return Ok((initial_state, self.state, self.radio.current_rf_channel()));
        }

        match self.state {
            StatePTX::IdleTx => {
                // The timer interrupt might have been triggered just after hopping, check and clear
                if timer {
                    Timer::clear_interrupt_retransmit();
                    Timer::clear_interrupt_ack();
                }
                // Interrupt received means that the user pushed a packet to the queue.
                if user_event {
                    self.send_packet();
                }
            }
            StatePTX::TransmitterTxNoAck => {
                // Transmission ended
                self.radio.finish_tx_no_ack();
     
                self.radio.prepare_for_hop();
                self.state = StatePTX::HopChannel;
            }
            StatePTX::TransmitterTx => {
                debug_assert!(disabled, "TransmitterTx de: {}, te: {}", disabled, timer);

                let packet = self
                    .prod_to_app
                    .grant(self.config.maximum_payload_size as usize + EsbHeader::header_size())
                    .map(PayloadW::new_from_radio);
                if let Ok(packet) = packet {
                    self.radio.prepare_for_ack(packet);
                    self.state = StatePTX::TransmitterWaitAck;
                } else {
                    self.radio.stop(true);
                    self.state = StatePTX::IdleTx;
                    return Err(Error::IncomingQueueFull);
                }

                // The radio will be disabled if we retransmit, because of that we need to take into
                // account the ramp-up time for TX
                self.timer
                    .set_interrupt_retransmit(self.config.retransmit_delay - RAMP_UP_TIME);

                // Takes into account the RX ramp-up time
                self.timer
                    .set_interrupt_ack(self.config.wait_for_ack_timeout + RAMP_UP_TIME);
            }
            StatePTX::TransmitterWaitAck => {
                let mut retransmit = false;
                if disabled {
                    // We got an ack, check it
                    Timer::clear_interrupt_ack();
                    if self.radio.check_ack()? {
                        // Everything went fine, `clear_interrupt_retransmit` also resets and stops
                        // the timer

                        Timer::clear_interrupt_retransmit();
                        self.attempts = 0;

                        self.radio.prepare_for_hop();
                        self.state = StatePTX::HopChannel;
                    } else {
                        // CRC mismatch, wait for retransmission
                        retransmit = true;
                    }
                } else {
                    debug_assert!(timer, "TransmitterWaitAck de: {}, te: {}", disabled, timer);
                    // Ack timeout
                    Timer::clear_interrupt_ack();
                    retransmit = true;
                }
                if retransmit {
                    self.radio.stop(true);
                    self.attempts += 1;
                    self.state = StatePTX::TransmitterWaitRetransmit;
                }
                if self.attempts > self.config.maximum_transmit_attempts {
                    Timer::clear_interrupt_retransmit();

                    // We reached the maximum number of attempts, `radio.stop()` dropped the radio
                    // grants and we will release the last packet and try the next one
                    if let Some(old_packet) = self.cons_from_app.read() {
                        old_packet.release();
                    }
                    self.attempts = 0;

                    if self.get_rf_channel() == self.addresses.rf_sync_channel {
                        // We are in the sync channel
                        self.send_packet();
                    } else {
                        self.radio.prepare_for_hop();
                        self.state = StatePTX::HopSyncChannel;
                    }
                    return Err(Error::MaximumAttempts);
                }
            }
            StatePTX::TransmitterWaitRetransmit => {
                debug_assert!(
                    timer,
                    "TransmitterWaitRetransmit de: {}, te: {}",
                    disabled, timer
                );
                // The timer interrupt cleared and stopped the timer by now
                self.send_packet();
            }

            StatePTX::HopChannel => {
                // When we arrive here, the transmitter has been put in the 
                // disabled state, we can change the channel
                debug_assert!(disabled, "HopChannel de: {}, te: {}", disabled, timer);
                if self.hop_channel().is_err(){
                    return Err(Error::RadioBusy);
                }

                self.radio.disable_disabled_interrupt();
                self.state = StatePTX::IdleTx;
            }

            StatePTX::HopSyncChannel => {
                // When we arrive here, the transmitter has been put in the 
                // disabled state, we can change the channel
                debug_assert!(disabled, "HopSyncChannel de: {}, te: {}", disabled, timer);
                if self.hop_to_sync_channel().is_err(){
                    return Err(Error::RadioBusy);
                }

                self.radio.disable_disabled_interrupt();
                self.state = StatePTX::IdleTx;
            }
        }
        Ok((initial_state, self.state, self.radio.current_rf_channel()))
    }

    fn send_packet(&mut self) {
        if let Some(packet) = self.cons_from_app.read().map(PayloadR::new) {
            let ack = !packet.no_ack();
            self.radio.transmit(packet, ack);
            if ack {
                self.state = StatePTX::TransmitterTx;
            } else {
                self.state = StatePTX::TransmitterTxNoAck;
            }
        } else {
            self.radio.disable_disabled_interrupt();
            self.state = StatePTX::IdleTx;
        }
    }

    pub fn get_state(&self) -> (StatePTX, u8) {
        (self.state, self.radio.current_rf_channel())
    }
}

impl<OutgoingLen, IncomingLen, Timer> EsbIrq<OutgoingLen, IncomingLen, Timer, StatePRX>
where
    OutgoingLen: ArrayLength<u8>,
    IncomingLen: ArrayLength<u8>,
    Timer: EsbTimer,
{
    /// Must be called inside the radio interrupt handler
    pub fn radio_interrupt(&mut self) -> Result<(StatePRX, StatePRX, u8), Error> {
        let Events { disabled, timer } = self.check_and_clear_flags();

        // We only trigger the interrupt in these three events, if we didn't trigger it then the
        // user did.
        let user_event = !disabled && !timer;
        let initial_state = self.state;

        if user_event && self.state != StatePRX::IdleRx {
            return Ok((initial_state, self.state, self.radio.current_rf_channel()));
        }

        match self.state {
            StatePRX::Receiver => {
                if timer {
                    if self.hop_or_listen_flag.load(Ordering::Acquire) {
                        self.hop_or_listen_flag.store(false, Ordering::Release);

                        // We are in the synchronization phase, hop directly to the next channel.
                        // This ensures that the receiver is in a state to receive the first packet
                        // from PTX, aligning to the transmit interval.
                        if self.sync_flag.load(Ordering::Acquire) || !self.config.power_saving{
                            self.sync_flag.store(false, Ordering::Release);

                            self.radio.prepare_for_hop();
                            self.state = StatePRX::HopChannel;
                            return Ok((initial_state, self.state, self.radio.current_rf_channel()));
                        }

                        // Not in the synchronization phase, disable the radio and wait for the next
                        // pre-listen window.
                        self.timer.set_interrupt_hop_or_listen(self.config.compute_hop_timeout());
                        self.radio.stop(false);
                        self.state = StatePRX::HopChannel;
                        return Ok((initial_state, self.state, self.radio.current_rf_channel()));
                    }
                    if self.sync_flag.load(Ordering::Acquire) {
                        self.sync_flag.store(false, Ordering::Release);

                        self.radio.prepare_for_hop();
                        self.state = StatePRX::HopSyncChannel;
                        return Ok((initial_state, self.state, self.radio.current_rf_channel()));
                    }
                }

                debug_assert!(disabled, "Receiver de: {}, te: {}", disabled, timer);
                // We got a packet, check it
                // The radio is turning to TX
                match self.radio.check_packet(&mut self.cons_from_app)? {
                    // Do nothing, the radio will return to rx
                    RxPayloadState::BadCRC => {}
                    RxPayloadState::NoAck => {
                        self.prepare_receiver(|this, grant| {
                            this.radio.complete_rx_no_ack(Some(grant));
                            Ok(())
                        })?;
                    }
                    RxPayloadState::RepeatedNoAck => {
                        // this goes back to rx
                        self.radio.complete_rx_no_ack(None);
                    }
                    RxPayloadState::Ack => {
                        self.timer.set_interrupt_sync(self.config.compute_sync_timeout());
                        // Listen window to listen for PTX retransmissions, if any
                        self.timer.set_interrupt_hop_or_listen(self.config.compute_retransmit_window());

                        self.state = StatePRX::TransmittingAck;
                    }
                    RxPayloadState::RepeatedAck => {
                        self.state = StatePRX::TransmittingRepeatedAck;
                    }
                }
            }
            StatePRX::TransmittingAck => {
                debug_assert!(disabled, "TransmittingAck de: {}, te: {}", disabled, timer);
                // We finished transmitting the acknowledgement, get ready for the next packet

                self.prepare_receiver(|this, grant| {
                    // This goes back to rx
                    this.radio.complete_rx_ack(Some(grant))?;
                    this.state = StatePRX::Receiver;
                    Ok(())
                })?;
            }
            StatePRX::TransmittingRepeatedAck => {
                debug_assert!(
                    disabled,
                    "TransmittingRepeatedAck de: {}, te: {}",
                    disabled, timer
                );
                // This goes back to rx
                self.radio.complete_rx_ack(None)?;
                self.state = StatePRX::Receiver;
            }
            StatePRX::IdleRx => {
                debug_assert!(
                    user_event,
                    "IdleRx de: {}, te: {}",
                    disabled, timer
                );
                self.start_receiving()?;
            }

            StatePRX::HopChannel => {
                // When we arrive here, the receiver has been put in the 
                // disabled state, we can change the channel
                debug_assert!(timer || disabled, "HopChannel de: {}, te: {}", disabled, timer);
                if self.hop_or_listen_flag.load(Ordering::Acquire) {
                    self.hop_or_listen_flag.store(false, Ordering::Release);
                }

                if self.hop_channel().is_err(){
                    return Err(Error::RadioBusy);
                }

                self.radio.complete_rx_hop();
                self.state = StatePRX::Receiver;
            }

            StatePRX::HopSyncChannel => {
                // When we arrive here, the receiver has been put in the 
                // disabled state, we can change the channel
                debug_assert!(disabled, "HopSyncChannel de: {}, te: {}", disabled, timer);
                if self.hop_to_sync_channel().is_err(){
                    return Err(Error::RadioBusy);
                }

                self.sync_flag.store(true, Ordering::Release);
                self.radio.complete_rx_hop();
                self.state = StatePRX::Receiver;
            }
        }
        Ok((initial_state, self.state, self.radio.current_rf_channel()))
    }

    /// Changes esb to the receiving state
    pub fn start_receiving(&mut self) -> Result<(), Error> {
        if self.state == StatePRX::IdleRx {
            self.prepare_receiver(|this, grant| {
                this.radio.start_receiving(grant, this.config.enabled_pipes);
                this.state = StatePRX::Receiver;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Stops the receiving
    pub fn stop_receiving(&mut self) {
        // Put the radio in a known state
        self.radio.stop(true);
        Timer::clear_interrupt_retransmit();
        Timer::clear_interrupt_ack();
        let _ = self.check_and_clear_flags();

        self.state = StatePRX::IdleRx;
    }

    fn prepare_receiver<F>(&mut self, f: F) -> Result<(), Error>
    where
        F: FnOnce(&mut Self, PayloadW<IncomingLen>) -> Result<(), Error>,
    {
        if let Ok(grant) = self
            .prod_to_app
            .grant(usize::from(self.config.maximum_payload_size) + EsbHeader::header_size())
            .map(PayloadW::new_from_radio)
        {
            f(self, grant)?;
            Ok(())
        } else {
            self.radio.stop(true);
            self.state = StatePRX::IdleRx;
            Err(Error::IncomingQueueFull)
        }
    }

    pub fn get_state(&self) -> (StatePRX, u8) {
        (self.state, self.radio.current_rf_channel())
    }
}
