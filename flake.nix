{
  description = "focus-stack: focus-bracket alignment and fusion (Rust library, CLI, C ABI for iOS / macOS, WebAssembly)";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  # nightly Rust (rust-src, for -Z build-std) for the WebAssembly builds only; see docs/wasm.md
  inputs.rust-overlay = { url = "github:oxalica/rust-overlay"; inputs.nixpkgs.follows = "nixpkgs"; };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in {
      packages = forAll (pkgs: rec {
        # the `focus-stack` command; the build runs the whole test suite (golden, regression, streaming, C ABI, CLI)
        focus-stack = pkgs.rustPlatform.buildRustPackage {
          pname = "focus-stack";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace.package.version;
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./crates ];
          };
          cargoLock.lockFile = ./Cargo.lock;
          cargoBuildFlags = [ "-p" "focus-stack-cli" ];
          cargoTestFlags = [ "--workspace" ];
          meta = {
            description = "Align and focus-stack a bracket of JPEG / PNG / TIFF frames";
            mainProgram = "focus-stack";
          };
        };
        default = focus-stack;
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer gcc ];
        };
        # `nix develop .#wasm --command scripts/build-wasm.sh`: the WebAssembly builds and the demo page (docs/wasm.md)
        wasm = let
          rust = (pkgs.extend rust-overlay.overlays.default).rust-bin.selectLatestNightlyWith (t: t.minimal.override {
            extensions = [ "rust-src" ];
            targets = [ "wasm32-unknown-unknown" ];
          });
        in pkgs.mkShell {
          packages = [ rust pkgs.wasm-bindgen-cli pkgs.binaryen pkgs.nodejs ]
            ++ pkgs.lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.chromium;
        };
      } // nixpkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
        # `nix develop .#browsers --command scripts/test-demo.sh`: the single-file demo from file:// in headless
        # Chromium, Firefox and WebKit (Playwright), checked against the command
        browsers = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc gcc imagemagick (python3.withPackages (p: [ p.playwright p.numpy p.pillow ])) ];
          PLAYWRIGHT_BROWSERS_PATH = pkgs.playwright-driver.browsers;
          PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "true";
        };
      });
    };
}
