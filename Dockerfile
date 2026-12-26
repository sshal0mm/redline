# syntax=docker/dockerfile:1
FROM node:24-bookworm-slim AS ui
WORKDIR /ui
COPY web/package*.json ./
RUN npm ci --ignore-scripts --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM rust:1.99-bookworm AS engine
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY contracts/ contracts/
COPY crates/ crates/
RUN cargo build -p redline-cli --release --locked

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=engine /src/target/release/redline /usr/local/bin/redline
COPY --from=ui /ui/dist/ /app/web/dist/
USER 65532:65532
EXPOSE 8787
ENTRYPOINT ["redline", "serve", "--hosted", "--bind", "0.0.0.0"]
CMD ["--port", "8787"]
