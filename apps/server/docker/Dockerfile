# Imagem do servidor: só o programa, sem sistema nem mais nada para manter em dia.
#
# Espera os executáveis em `amd64/` e `arm64/`, compilados para musl, e as licenças, ao lado deste
# arquivo.
FROM scratch
ARG TARGETARCH
COPY ${TARGETARCH}/bandolargo-servidor /servidor
COPY LICENSE THIRD-PARTY-LICENSES.txt /
ENV BANDO_DADOS=/dados
VOLUME /dados
EXPOSE 47800 47800/udp
HEALTHCHECK --interval=60s --timeout=10s --start-period=10s CMD ["/servidor", "saude"]
ENTRYPOINT ["/servidor"]
