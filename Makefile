# cm93-charts-server — build / test / run helpers.
#
# Override any variable on the command line, e.g.:
#   make serve CHARTS=/path/to/cm93 LISTEN=0.0.0.0:9000 MAXZOOM=14

# --- Configuration -----------------------------------------------------------

# CM93 dataset directory (must contain CM93OBJ.DIC at or under it).
# Defaults to the ./charts symlink — create it once per machine, e.g.:
#   ln -sfn /path/to/cm93_2015 charts
CHARTS    ?= ./charts
# Address the tile server binds to.
LISTEN    ?= 0.0.0.0:8080
# Zoom bounds advertised + served.
MINZOOM   ?= 0
MAXZOOM   ?= 16
# How many decoded cells the server keeps in memory.
CELLCACHE ?= 256
# Finer (up to 5) or coarser (down to -5) charts at each zoom.
DETAIL    ?= 0

# Real-chart tests read this; export so `make test` picks it up.
# Absolute: cargo runs each test from its crate dir, where ./charts does not exist.
export CM93_REAL_CHART_DIR ?= $(abspath $(CHARTS))

CARGO ?= cargo
SERVER_BIN := target/release/cm93-charts-server
CLI_BIN    := target/release/cm93

.DEFAULT_GOAL := help

# --- Primary targets ---------------------------------------------------------

.PHONY: build
build: ## Build the whole workspace (release)
	$(CARGO) build --release --workspace

.PHONY: build-debug
build-debug: ## Build the whole workspace (debug)
	$(CARGO) build --workspace

.PHONY: test
test: ## Run all tests (real-chart tests use CHARTS if present)
	$(CARGO) test --workspace

.PHONY: charts
charts: ## Symlink ./charts -> CM93_DIR (set CM93_DIR=/path/to/cm93_2015)
ifndef CM93_DIR
	$(error set CM93_DIR, e.g. make charts CM93_DIR=/path/to/cm93_2015)
endif
	ln -sfn "$(CM93_DIR)" charts
	@echo "charts -> $$(readlink charts)"

.PHONY: serve
serve: $(SERVER_BIN) ## Run the tile server against $(CHARTS)
	$(SERVER_BIN) "$(CHARTS)" \
		--listen $(LISTEN) \
		--min-zoom $(MINZOOM) \
		--max-zoom $(MAXZOOM) \
		--cell-cache $(CELLCACHE) \
		--detail $(DETAIL)

# --- Convenience -------------------------------------------------------------

.PHONY: fmt
fmt: ## Format all code
	$(CARGO) fmt --all

.PHONY: fmt-check
fmt-check: ## Check formatting without modifying files
	$(CARGO) fmt --all -- --check

.PHONY: clippy
clippy: ## Lint with clippy, warnings as errors
	$(CARGO) clippy --workspace --all-targets -- -D warnings

.PHONY: check
check: fmt-check clippy test ## fmt-check + clippy + test (CI gate)

.PHONY: tile
tile: $(CLI_BIN) ## Batch-render $(CHARTS) to an MBTiles file (OUT=, ZOOM=)
	$(CLI_BIN) tile "$(CHARTS)" \
		--mbtiles $(OUT) \
		--zoom $(ZOOM)

.PHONY: s101
s101: OUT = /tmp/cm93-s101
s101: $(CLI_BIN) ## Convert $(CHARTS) to S-101 (OUT=)
	$(CLI_BIN) s101 "$(CHARTS)" --out "$(OUT)"

.PHONY: inspect
inspect: $(CLI_BIN) ## Summarize $(CHARTS) feature classes (FORMAT=text|json)
	$(CLI_BIN) inspect "$(CHARTS)" --format $(FORMAT)

.PHONY: deb
deb: build ## Build a Debian package into target/debian (needs cargo-deb)
	$(CARGO) deb --package cm93-charts-server --no-build

.PHONY: clean
clean: ## Remove build artifacts
	$(CARGO) clean

# Defaults for the parameterised targets above.
OUT    ?= /tmp/cm93.mbtiles
ZOOM   ?= 6-14
FORMAT ?= text

# --- Internal ----------------------------------------------------------------

# Build the binaries on demand so `make serve` / `make tile` just work.
$(SERVER_BIN):
	$(CARGO) build --release -p cm93-charts-server

$(CLI_BIN):
	$(CARGO) build --release -p cm93-cli

.PHONY: help
help: ## Show this help
	@grep -hE '^[a-zA-Z0-9_-]+:.*?## ' $(MAKEFILE_LIST) \
		| awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-14s\033[0m %s\n", $$1, $$2}'
	@echo ""
	@echo "Config (override on the command line):"
	@echo "  CHARTS=$(CHARTS)"
	@echo "  LISTEN=$(LISTEN)  MINZOOM=$(MINZOOM)  MAXZOOM=$(MAXZOOM)  CELLCACHE=$(CELLCACHE)"
