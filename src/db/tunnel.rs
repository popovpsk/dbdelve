//! The transport owns a dial address, never the database's TLS identity.
use super::{DbError, ServerConfig, SshTunnel, plain_error, proxy, ssh};
use std::{net::SocketAddr, sync::Arc};

pub(super) enum TunnelConfig<'a> {
    Ssh(&'a SshTunnel),
    Proxy(&'a proxy::Proxy),
}

/// A profile naming more than one way in is refused, never given precedence
/// silently. SSH through a proxy is `~/.ssh/config`'s `ProxyCommand`.
pub(super) fn selected<'a>(
    ssh: Option<&'a SshTunnel>,
    proxy: Option<&'a proxy::Proxy>,
) -> Result<Option<TunnelConfig<'a>>, DbError> {
    match (ssh, proxy) {
        (Some(ssh), None) => Ok(Some(TunnelConfig::Ssh(ssh))),
        (None, Some(proxy)) => {
            proxy.validate().map_err(plain_error)?;
            Ok(Some(TunnelConfig::Proxy(proxy)))
        }
        (None, None) => Ok(None),
        _ => Err(plain_error(
            "Choose either SSH or a proxy, not both.".into(),
        )),
    }
}

pub(super) enum Tunnel {
    Ssh(ssh::Tunnel),
    Proxy(proxy::Tunnel),
}
impl Tunnel {
    pub fn open(config: TunnelConfig<'_>, host: &str, port: u16) -> Result<Self, DbError> {
        match config {
            TunnelConfig::Ssh(config) => ssh::Tunnel::open(config, host, port).map(Self::Ssh),
            TunnelConfig::Proxy(config) => proxy::Tunnel::open(config, host, port).map(Self::Proxy),
        }
    }
    pub fn dial(&self) -> Result<SocketAddr, DbError> {
        match self {
            Self::Ssh(t) => t.dial(),
            Self::Proxy(t) => t.dial(),
        }
    }
    pub fn explain(&self, error: DbError) -> DbError {
        match self {
            Self::Ssh(t) => t.explain(error),
            Self::Proxy(t) => t.explain(error),
        }
    }
}
pub(super) fn tunnelled<C>(
    server: &ServerConfig,
    default_port: u16,
    connect: impl FnOnce(Option<Arc<Tunnel>>) -> Result<C, DbError>,
) -> Result<C, DbError> {
    let Some(config) = selected(server.ssh.as_ref(), server.proxy.as_ref())? else {
        return connect(None);
    };
    let tunnel = Arc::new(Tunnel::open(
        config,
        &server.host,
        server.port.unwrap_or(default_port),
    )?);
    connect(Some(tunnel.clone())).map_err(|error| tunnel.explain(error))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_transport_never_connects() {
        let server = ServerConfig {
            ssh: Some(SshTunnel::default()),
            proxy: Some(proxy::Proxy::default()),
            ..Default::default()
        };
        let error = tunnelled(&server, 5432, |_| -> Result<(), DbError> {
            panic!("must not connect")
        })
        .unwrap_err();
        assert!(error.message.contains("not both"));
    }
    #[test]
    fn direct_transport_does_not_spawn() {
        tunnelled(&ServerConfig::default(), 5432, |t| {
            assert!(t.is_none());
            Ok(())
        })
        .unwrap();
    }
}
