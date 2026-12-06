# Opening legato on a Mac

A file received through a browser, Teams or Mail is quarantined, and macOS
then judges its signature:

| The app is… | What the person sees |
| --- | --- |
| unsigned | « is damaged », and no way past it |
| signed ad hoc (`build.sh` with `rcodesign`, no account) | « Apple could not verify… », then **Open Anyway** in the settings |
| signed Developer ID **and notarized** | it opens with a double-click |

`build.sh` signs with [`rcodesign`](https://github.com/indygreg/apple-platform-rs/releases)
(a binary to put in the `PATH`), from Linux as from a Mac.

## Without an Apple account: the first opening

1. Double-click `legato-macos-arm64.app`, close the message (**Done**).
2. System Settings › Privacy & Security, at the very bottom:
   **Open Anyway**, then the Mac's password.

The next times, the app opens directly. In one line, in the Terminal:

```sh
xattr -dr com.apple.quarantine ~/Downloads/legato-macos-arm64.app
```

## With an Apple Developer account: the direct opening

The Apple Developer Program is needed ($99 a year, personally or in the
company's name). Once and for all:

1. **The Developer ID Application certificate.** Generate the key and the request:

   ```sh
   mkdir -p ~/.config/legato-signing && cd ~/.config/legato-signing
   openssl req -new -newkey rsa:2048 -nodes -keyout devid.key -out devid.csr \
     -subj "/CN=Your Name/C=FR"
   ```

   On developer.apple.com › Certificates › **+** › *Developer ID Application*,
   send `devid.csr`, download the `.cer`, then:

   ```sh
   openssl x509 -inform der -in developerID_application.cer -out devid.pem
   # -legacy: rcodesign does not read OpenSSL 3's default encryption
   openssl pkcs12 -export -legacy -inkey devid.key -in devid.pem -out devid.p12
   printf '%s' 'the-p12-password' > p12.pass && chmod 600 p12.pass devid.*
   ```

   (From a Mac where the certificate is already in the keychain: export it as
   `.p12` from Keychain Access.)

2. **The notarization key.** App Store Connect › Users and Access ›
   Integrations › Team API Keys, role *Developer*. Note the Issuer ID and the
   Key ID, download `AuthKey_<KEY_ID>.p8`, then:

   ```sh
   rcodesign encode-app-store-connect-api-key -o notary.json \
     <ISSUER_ID> <KEY_ID> AuthKey_<KEY_ID>.p8
   chmod 600 notary.json
   ```

Then, every build:

```sh
LEGATO_MACOS_P12=~/.config/legato-signing/devid.p12 \
LEGATO_MACOS_P12_PASSWORD_FILE=~/.config/legato-signing/p12.pass \
LEGATO_NOTARY_KEY=~/.config/legato-signing/notary.json \
./build.sh mac
```

`build.sh` signs with the hardened runtime, sends the app to Apple, waits for
the answer (a few tens of seconds) and staples the ticket into the bundle: the
app then opens directly, even offline. These files are secrets: they stay out
of the repository.
