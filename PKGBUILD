pkgname=notree
pkgver=0.1.0
pkgrel=1
pkgdesc='Local canvas notebook for Git repositories, Markdown and source references'
arch=('x86_64')
url='https://github.com/yunqinglt/notree'
license=('LicenseRef-Notree')
depends=('bash' 'ca-certificates' 'cairo' 'git' 'glib2' 'glibc' 'graphene'
         'gtk4>=1:4.16' 'libadwaita>=1:1.5' 'libgcc' 'pango')
makedepends=('cargo' 'cmake')
checkdepends=('desktop-file-utils')
optdepends=('poppler: PDF page previews using pdftoppm')
options=('!debug' '!lto')
source=("$url/releases/download/v$pkgver/$pkgname-$pkgver.tar.gz")
sha256sums=('9d0dac89b61dae8bc1618f9b7b73b865f6d28c3f7b2713584ac990dddd1551eb')

_app_id=io.github.yunqinglt.Notree

prepare() {
    cd "$pkgname-$pkgver"
    cargo fetch --locked --target "$CARCH-unknown-linux-gnu"
}

build() {
    cd "$pkgname-$pkgver"
    cargo build --frozen --release --target-dir "$srcdir/target" -p notree-app
}

check() {
    cd "$pkgname-$pkgver"
    cargo test --frozen --release --target-dir "$srcdir/target" --workspace
    desktop-file-validate "data/$_app_id.desktop"
    "$srcdir/target/release/notree" --version | grep -Fx "Notree $pkgver"
}

package() {
    cd "$pkgname-$pkgver"
    install -Dm755 "$srcdir/target/release/notree" "$pkgdir/usr/bin/notree"
    install -Dm644 "data/$_app_id.desktop" -t "$pkgdir/usr/share/applications"
    install -Dm644 "data/$_app_id.svg" -t "$pkgdir/usr/share/icons/hicolor/scalable/apps"
    install -Dm644 data/LICENSE-STATUS -t "$pkgdir/usr/share/licenses/$pkgname"
    install -Dm644 README.md Cargo.toml Cargo.lock -t "$pkgdir/usr/share/doc/$pkgname"
    cp -r crates docs "$pkgdir/usr/share/doc/$pkgname/"
}
