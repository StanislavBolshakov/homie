# The runtime image of HOMIE: one static binary in distroless, as non-root.
#
# The binary is built outside of this file, once per architecture: the build
# context holds `dist/linux/<arch>/homie` and nothing else. Its mode of
# execution is given here, not taken from the context: an artifact of the CI
# has none.
#
# Both bases are pinned by digest.
ARG BASE=gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
ARG CERTS=gcr.io/distroless/base-debian12:nonroot@sha256:7f0c72cd138b442ae0deeb69c08b1acf5525439ba251a49ad93c320a061567e5

# The system roots alone come out of the larger image: the static one has no
# certificates.
FROM ${CERTS} AS certificates

FROM ${BASE}
ARG TARGETARCH
COPY --from=certificates /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --chmod=0755 dist/linux/${TARGETARCH}/homie /homie

# 65532, the user of the `nonroot` tag.
USER nonroot:nonroot

# /livez, /readyz and /metrics. Plain HTTP, in the pod.
EXPOSE 8080

ENTRYPOINT ["/homie"]
CMD ["--config", "/etc/homie/config.yaml"]
