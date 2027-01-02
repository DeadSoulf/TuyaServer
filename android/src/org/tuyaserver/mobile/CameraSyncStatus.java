package org.tuyaserver.mobile;

/** Outcome of synchronization, not proof of available video or a healthy Frigate. */
final class CameraSyncStatus {
 enum State {
  PENDING("Настройки сохранены, но Frigate не подтвердил их получение."),
  LEGACY_PENDING("Настройки сохранены в реестре. Для автоматической синхронизации обновите HomeAiServer."),
  RESTART_REQUIRED("Настройки переданы, но запрос перезапуска Frigate не подтверждён."),
  RESTART_REQUESTED("Настройки переданы. Frigate принял запрос перезапуска. Дождитесь восстановления видеопотоков."),
  SYNCHRONIZED("Настройки переданы. Видеопоток ещё не проверен."),
  LEGACY_RESTART_REQUIRED("Настройки переданы старому серверу, но автоматический перезапуск не подтверждён. Обновите HomeAiServer."),
  UNKNOWN("Сервер не подтвердил состояние синхронизации. Обновите список камер и проверьте настройки.");
  final String message;
  State(String message){this.message=message;}
 }

 static State from(Boolean pending,Boolean restartRequired,Boolean restartRequested){
  if(Boolean.TRUE.equals(pending))return restartRequired==null&&restartRequested==null?State.LEGACY_PENDING:State.PENDING;
  if(Boolean.TRUE.equals(restartRequired))return pending==null&&restartRequested==null?State.LEGACY_RESTART_REQUIRED:State.RESTART_REQUIRED;
  if(Boolean.FALSE.equals(pending)&&Boolean.FALSE.equals(restartRequired)&&Boolean.TRUE.equals(restartRequested))return State.RESTART_REQUESTED;
  if(Boolean.FALSE.equals(pending)&&Boolean.FALSE.equals(restartRequired))return State.SYNCHRONIZED;
  return State.UNKNOWN;
 }

 static boolean validTarget(String id,long revision){return id!=null&&id.matches("cam_[0-9a-f]{32}")&&revision>0;}
 static boolean retryable(String id,long revision,Boolean pending,Boolean restartRequired){
  return validTarget(id,revision)&&pending!=null&&restartRequired!=null&&(Boolean.TRUE.equals(pending)||Boolean.TRUE.equals(restartRequired));
 }

 /** Limit the extended HTTPS timeout to explicit camera mutations. */
 static boolean extendedMutationTimeout(String path,boolean write){
  return write&&("/cameras".equals(path)||"/cameras/archive".equals(path)||"/cameras/apply".equals(path)||"/cameras/restart-frigate".equals(path));
 }
}
