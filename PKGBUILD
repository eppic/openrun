# Maintainer: eppic
pkgname=openrun
pkgver=0.1.0
pkgrel=1
pkgdesc='open and run: a better xdg-open and ./ for the terminal'
arch=('x86_64' 'aarch64')
url='https://github.com/eppic/openrun'
license=('GPL-3.0-or-later')
depends=('gcc-libs' 'glibc' 'xdg-utils')
makedepends=('cargo')
# Release builds carry no debug info, so skip the empty openrun-debug package.
options=('!debug')
optdepends=(
  'fzf: pick a file when a target is not found'
  'glib2: show files in the file manager (open --reveal)'
)
source=("$pkgname-$pkgver.tar.gz::$url/archive/refs/tags/v$pkgver.tar.gz")
sha256sums=('SKIP')

prepare() {
  cd "$pkgname-$pkgver"
  export RUSTUP_TOOLCHAIN=stable
  cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
  cd "$pkgname-$pkgver"
  export RUSTUP_TOOLCHAIN=stable
  export CARGO_TARGET_DIR=target
  cargo build --frozen --release
}

check() {
  cd "$pkgname-$pkgver"
  export RUSTUP_TOOLCHAIN=stable
  cargo test --frozen
}

package() {
  cd "$pkgname-$pkgver"
  make install-files DESTDIR="$pkgdir" PREFIX=/usr
  install -Dm644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
  install -Dm644 README.md "$pkgdir/usr/share/doc/$pkgname/README.md"
  install -Dm644 config.example.toml "$pkgdir/usr/share/doc/$pkgname/config.example.toml"
}
