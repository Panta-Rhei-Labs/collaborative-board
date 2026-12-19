FROM rust:1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85 AS build
WORKDIR /src
COPY . .
RUN cargo build --locked --release --package collaborative-board-server && \
    install -m 755 target/release/collaborative-board-server /usr/local/bin/

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --from=build /usr/local/bin/collaborative-board-server /usr/local/bin/
RUN install -d -m 700 -o 10001 -g 10001 /var/lib/board
USER 10001:10001
ENV DATABASE_URL=sqlite:///var/lib/board/board.sqlite3 BOARD_STORAGE=/var/lib/board/objects
ENTRYPOINT ["collaborative-board-server"]
