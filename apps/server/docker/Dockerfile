# Imagem do servidor: só o programa, sem sistema nem mais nada para manter em dia.
#
# Espera os executáveis em `amd64/` e `arm64/`, ao lado deste arquivo, compilados para musl.
FROM scratch
ARG TARGETARCH
COPY ${TARGETARCH}/bandolargo-servidor /servidor
ENV BANDO_DADOS=/dados
VOLUME /dados
EXPOSE 47800
HEALTHCHECK --interval=60s --timeout=10s --start-period=10s CMD ["/servidor", "saude"]
ENTRYPOINT ["/servidor"]
