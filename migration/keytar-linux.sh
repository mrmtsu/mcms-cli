#!/bin/sh
# Only mount the verified candidate and this test. No host keychain, HOME or Docker socket.
set -eu
if [ "${1:-}" != --container ]; then
  archive=${1:?pass the verified Linux tar.gz for the Docker architecture}
  case "$archive" in
    *-aarch64-unknown-linux-gnu.tar.gz) platform=linux/arm64 ;;
    *-x86_64-unknown-linux-gnu.tar.gz) platform=linux/amd64 ;;
    *) echo 'Expected a Linux release archive' >&2; exit 1 ;;
  esac
  python3 - "$archive" <<'PYTHON'
import hashlib, json, pathlib, sys
archive = pathlib.Path(sys.argv[1])
manifest = json.loads(pathlib.Path(str(archive) + ".json").read_bytes())
if hashlib.sha256(archive.read_bytes()).hexdigest() != manifest["sha256"]:
    raise SystemExit("Archive checksum mismatch")
PYTHON
  path=$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")
  script=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
  exec docker run --rm --platform "$platform" \
    --mount "type=bind,src=$path,dst=/archive.tgz,readonly" \
    --mount "type=bind,src=$script,dst=/check.sh,readonly" \
    rust:1.88-slim-bookworm sh /check.sh --container
fi

test -f /.dockerenv && test -f /archive.tgz && test -f /check.sh || exit 1
cd /tmp
tar -xOf /archive.tgz microcms > /tmp/microcms
chmod 755 /tmp/microcms
sed -i 's|http://deb.debian.org|https://deb.debian.org|g' /etc/apt/sources.list.d/debian.sources
apt-get -qq update
DEBIAN_FRONTEND=noninteractive apt-get -qq install --no-install-recommends -y \
  dbus-daemon libsecret-tools gnome-keyring nodejs libnode-dev libsecret-1-dev pkg-config g++ ca-certificates
node --version
# From the e731cb0 lockfiles. Build the native binding, never run npm install hooks.
mkdir /tmp/keytar /tmp/node-addon-api
fetch_package(){
  node -e '
    const [name,ver,expected] = process.argv.slice(1)
    const file=name+"-"+ver+".tgz"
    require("https").get("https://registry.npmjs.org/"+name+"/-/"+file,{timeout:20000},r=>{
      if(r.statusCode!==200) throw Error("unexpected registry HTTP status "+r.statusCode)
      let chunks=[]
      r.on("data",c=>chunks.push(c))
      r.on("end",()=>{
        const bytes=Buffer.concat(chunks)
        if(require("crypto").createHash("sha512").update(bytes).digest("base64")!==expected) throw Error("lockfile mismatch")
        console.log(file+" SHA512 verified")
        require("fs").writeFileSync(file,bytes)
      })
    }).on("timeout",()=>process.exit(1))' "$1" "$2" "$3"
  tar -xzf "$1-$2.tgz" -C "$1" --strip-components=1
}
fetch_package keytar 7.9.0 'VPD8mtVtm5JNtA2AErl6Chp06JBfy7diFQ7TQQhdpWOl6MrCRB+eRbvAZUsbGQS9kiMq0coJsy0W0vHpDCkWsQ=='
fetch_package node-addon-api 4.3.0 '73sE9+3UaLYYFmDsFZnqCInzPyh3MqIwZO9cw58yIqAZhONrrabrYyYe3TuIqtIiOuTXVhsGau8hcrhhwSsDIQ=='
cd /tmp/keytar
mkdir -p build/Release
g++ -shared -std=c++17 -fPIC -DNAPI_VERSION=3 -DNAPI_DISABLE_CPP_EXCEPTIONS \
  -I/usr/include/node -I/tmp/node-addon-api $(pkg-config --cflags libsecret-1) \
  src/async.cc src/main.cc src/keytar_posix.cc -o build/Release/keytar.node $(pkg-config --libs libsecret-1)
cd /tmp
useradd -d /tmp/probe -m probe
install -o probe -g probe -m 700 -d /tmp/probe/run /tmp/probe/.local/share/keyrings
cat > /tmp/test.cjs <<'JS'
const keytar=require('/tmp/keytar')
const keys=Array.from({length:4},()=>require('crypto').randomBytes(32).toString('hex'))
const check=(x,msg)=>{if(!x) throw new Error(msg)}
function cli(args,input=''){
  const p=require('child_process').spawnSync('/tmp/microcms',[...args,'--json'],{input,encoding:'utf8',timeout:12000})
  check(p.status===0,'CLI exit')
  check(!keys.some(k=>p.stdout.includes(k)||p.stderr.includes(k)),'CLI secret exposed')
  const output=JSON.parse(p.stdout)
  check(output.ok===true,'CLI ok')
  return output.data
}
async function test(account,opts,source,pre,post) {
  const svc='mcms-cli'
  const args=['--service-domain','mock',...opts]
  const status=()=>cli(['auth','status',...args])
  check((await keytar.getPassword(svc,account))===null&&!status().apiKeyAvailable,'dirty initial keyring')
  await keytar.setPassword(svc,account,pre)
  check(status().apiKeySourceDetail===source&&status().apiKeyAvailable,'keytar->Rust')
  check(cli(['auth','login',...args]).apiKeyStored===true,'Rust login')
  check((await keytar.getPassword(svc,account))===pre,'keytar->Rust->keytar')
  console.log(source+' keytar -> Rust PASS')
  check(cli(['auth','login','--api-key-stdin',...args],post+'\n').apiKeyStored===true,'Rust stdin login')
  check((await keytar.getPassword(svc,account))===post,'Rust->keytar')
  check(cli(['auth','status',...opts]).apiKeySourceDetail===source,'credential source')
  const config=require('fs').readFileSync(process.env.MICROCMS_CLI_CONFIG_HOME+'/mcms-cli/config.json','utf8')
  check(!keys.some(k=>config.includes(k)),'secret in config')
  console.log(source+' Rust -> keytar PASS')
}
(async()=>{
   await test('profile:work',['--profile','work'],'keychain_profile',keys[0],keys[1])
   await test('service:mock',[],'keychain_service',keys[2],keys[3])
})().catch(e=>{console.error(keys.some(k=>e.message.includes(k))?'redacted failure':e.message);process.exit(1)})
JS
cat > /tmp/session.sh <<'SESSION'
set -eu
cd "$HOME"
umask 077
head -c 20 /dev/urandom | base64 | tr -d '\n' | gnome-keyring-daemon --unlock --components=secrets > /dev/null 2>&1
gnome-keyring-daemon --start --components=secrets > /dev/null 2>&1
echo "Private Secret Service ready"
node /tmp/test.cjs
SESSION
runuser -u probe -- env -i HOME=/tmp/probe USER=probe PATH=/usr/bin:/bin \
  XDG_RUNTIME_DIR=/tmp/probe/run XDG_DATA_HOME=/tmp/probe/.local/share \
  MICROCMS_CLI_CONFIG_HOME=/tmp/probe/config timeout 45 dbus-run-session -- sh /tmp/session.sh
