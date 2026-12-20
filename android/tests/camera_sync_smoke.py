"""Source-level checks for the camera save/retry lifecycle and transport bounds."""
from pathlib import Path
root=Path(__file__).resolve().parents[1]
src=root/"src/org/tuyaserver/mobile"
main=(src/"MainActivity.java").read_text()
wall=(src/"CameraWall.java").read_text()
api=(src/"Api.java").read_text()
noise=(src/"NoiseTransport.java").read_text()
save=main.split(" void cameraAddDiscovered(",1)[1].split(" private static Boolean cameraSyncFlag(",1)[0]
retry=main.split(" void cameraRetrySync(",1)[1].split(" void onvifDiscover(",1)[0]
assert save.count('client.post("/cameras",auth,body)')==1
assert 'client.post("/cameras/apply"' not in save
assert "Просмотр и запись всех камер кратковременно прервутся." in save
assert "cameraSyncState(result).message" in save
assert "cameraSyncRetryable(accepted)" in save
assert "cameraRetrySync(accepted)" in save and "refreshOnClose[0]=true" in save
assert "не подтверждено. Проверьте реестр перед повторным добавлением." in save
assert "if(inspect)" in save and "field.setEnabled(false)" in save
assert 'body.remove("password")' in save and 'body.remove("username")' in save
assert 'password.setText("")' in save
assert retry.count('client.post("/cameras/apply",auth,body)')==1
assert retry.count("client.post(")==1 # no new save or separate restart call
assert '.put("id",id).put("revision",revision)' in retry
assert "!admin()" in retry and "!auth.equals(token)" in retry and "g!=generation" in retry
assert "cameraSyncRetryable(row)" in retry and "cameraSyncState(result).message" in retry
assert 'dialog.setCancelable(false)' in retry and 'dialog.setCancelable(true)' in retry
assert 'positive.setOnClickListener(click->dialog.dismiss())' in retry
assert "a.admin()&&MainActivity.cameraSyncRetryable(row)" in wall and "a.cameraRetrySync(row)" in wall
assert '"pending","restart_required","revision"' in wall
assert 'CameraSyncStatus.extendedMutationTimeout(path,body!=null)?60000:' in api
assert 'responseDeadline=System.nanoTime()+TimeUnit.SECONDS.toNanos(90)' in noise
print("ANDROID CAMERA SYNC PASS: one save, explicit retry only for unresolved sync, no client-side restart, safe uncertain result and bounded HTTPS/Noise")
