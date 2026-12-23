//! What all requests go through. Any of them ends within half a second of being cancelled, also while it waits for a server.
//!
//! ureq can close its connections from outside, but on Windows a read that is already waiting goes on waiting.
//! So reads wait in small slices here, and look up in between. This sits below the encryption, where a slice that brings nothing does no harm.

use crate::Cancel;
use std::{io, time::Duration};
use ureq::{
    Agent, Error,
    unversioned::{
        resolver::DefaultResolver,
        transport::{
            Buffers, ConnectProxyConnector, ConnectionDetails, Connector, NextTimeout, RustlsConnector, TcpConnector,
            Transport,
        },
    },
};

const USER_AGENT: &str = concat!("Booty/", env!("CARGO_PKG_VERSION"));
const SLICE: Duration = Duration::from_millis(400);

/// Files may take as long as they need, but not stand still.
const STILL: Duration = Duration::from_secs(30);

pub(crate) fn agent(halt: &Cancel) -> Agent {
    let config = Agent::config_builder()
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        .max_redirects(3)
        .timeout_resolve(Some(Duration::from_secs(10)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(STILL))
        .timeout_per_write(Some(STILL))
        .build();
    let connector =
        ().chain(ConnectProxyConnector::default())
            .chain(TcpConnector::default())
            .chain(Watch(halt.clone()))
            .chain(RustlsConnector::default());
    Agent::with_parts(config, connector, DefaultResolver::default())
}

#[derive(Debug)]
struct Watch(Cancel);

impl<In: Transport> Connector<In> for Watch {
    type Out = Watched<In>;

    fn connect(&self, _: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, Error> {
        Ok(chained.map(|inner| Watched { inner, halt: self.0.clone() }))
    }
}

#[derive(Debug)]
struct Watched<T> {
    inner: T,
    halt: Cancel,
}

impl<T: Transport> Transport for Watched<T> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.inner.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        let whole = timeout.for_read();
        let mut left = *whole.after;
        loop {
            if self.halt.is_cancelled() {
                return Err(io::Error::from(io::ErrorKind::ConnectionAborted).into());
            }
            let slice = left.min(SLICE);
            match self.inner.await_input(NextTimeout { after: slice.into(), per_read: None, ..whole }) {
                Err(Error::Timeout(_)) if left > slice => left -= slice,
                other => return other,
            }
        }
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }
}
