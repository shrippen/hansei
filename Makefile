VERSION ?= dev

.PHONY: build kde check test demo release clean

build:            ## hansei (core, terminal interface, daemon) into bin/
	HANSEI_VERSION=$(VERSION) cargo install --path crates/hansei --root . --locked --no-track --force

kde:              ## the KDE app into kde/build/bin/
	cmake -S kde -B kde/build -DCMAKE_BUILD_TYPE=Release -G Ninja
	cmake --build kde/build

test:
	cargo test --workspace --locked

check:            ## structure limits, format, lint and tests
	pipx run tools/structure-check.py
	cargo fmt --all --check
	cargo clippy --workspace --all-targets --locked -- -D warnings
	cargo clippy -p hansei --features demo --locked -- -D warnings
	cargo test --workspace --locked --quiet

demo:             ## internal: demo with Studio Weber data (demo/start.sh de|en app|tui)
	demo/start.sh de

release:          ## builds what ships and fails on demo leftovers
	scripts/check-release.sh $(VERSION)

clean:
	rm -rf bin build-demo target kde/build kde/build-demo
