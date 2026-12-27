# TuyaServer Edge 0.1.1, one pilot per router. Edit a local copy only.
# Verify signed release and upload archive + edge01-data/node.json first.
# RouterOS import is not transactional. After a failed import inspect and use rollback.rsc.
{
    :local hubIP [:toip "REPLACE_WITH_PRIVATE_HUB_IPV4"]
    :local ownerTag "TuyaServer-Edge01-v011"
    :local baseDir ""
    :if ([:typeof $hubIP] != "ip") do={ :error "Set a private IPv4 Hub address" }
    :if (!(($hubIP in 10.0.0.0/8) || ($hubIP in 172.16.0.0/12) || ($hubIP in 192.168.0.0/16)) || ($hubIP in 172.31.250.0/30)) do={ :error "Invalid Hub network" }
    :if ([/system/resource/get architecture-name] != "arm64") do={ :error "Requires arm64" }
    :if ([/system/device-mode/get container] != true) do={ :error "Container mode required" }
    :if ([/system/resource/get free-hdd-space] < 47185920) do={ :error "Need 45 MiB free after upload" }
    :if ([:len [/interface/find where name="zerotier1" and running=yes]] != 1) do={ :error "ZeroTier not running" }
    :if ([:len [/ip/address/find where address~"^172[.]31[.]250[.][0-3]/"]] > 0) do={ :error "Edge address conflict" }
    :foreach routeID in=[/ip/route/find where dst-address!=0.0.0.0/0] do={
        :local prefix4 [/ip/route/get $routeID dst-address]
        :if ((172.31.250.0 in $prefix4) || (172.31.250.1 in $prefix4) || (172.31.250.2 in $prefix4) || (172.31.250.3 in $prefix4)) do={ :error "Edge subnet overlaps a route" }
    }
    :if ([:len [/file/find where name="flash"]] > 0) do={ :set baseDir "flash/" }
    :local imagePath ($baseDir . "tuyaserver-edge-0.1.1-linux-arm64.tar.gz")
    :local dataPath ($baseDir . "edge01-data")
    :local rootPath ($baseDir . "edge01-root")
    :local nodePath ($dataPath . "/node.json")
    :if ([:len [/file/find where name=$rootPath]] > 0) do={ :error "Root directory already exists" }
    :if ([:len [/file/find where name=$imagePath]] != 1) do={ :error "Missing verified archive" }
    :if ([:len [/file/find where name=$nodePath]] != 1) do={ :error "Missing node.json" }
    :local nodeCfg [:deserialize from=json value=[/file/get [/file/find where name=$nodePath] contents]]
    :if (($nodeCfg->"Endpoint") != ("https://" . $hubIP . ":9443")) do={ :error "Hub endpoint mismatch" }
    :set nodeCfg
    :local layerPath [:tostr [/container/config/get layer-dir]]
    :if (($layerPath != "") && ($layerPath != "layers") && ($layerPath != "/layers") && ($layerPath != "flash/layers")) do={ :error "Check global layer-dir, internal storage only" }
    :local workDir [:tostr [/container/config/get tmpdir]]
    :if (($workDir != "") && ($workDir != "tmp") && ($workDir != "/tmp") && ($workDir != "flash/tmp")) do={ :error "Check global container tmpdir, internal storage only" }
    :if ([:len [/interface/find where name="veth-edge01" or name="br-edge01"]] > 0) do={ :error "Edge interface exists" }
    :if ([:len [/container/find where name="tuya-edge01"]] > 0) do={ :error "Container exists" }
    :if ([:len [/container/mounts/find where list="EDGE01_DATA" or src=$dataPath]] > 0) do={ :error "Mount exists" }
    :if (([:len [/ip/firewall/filter/find where comment=$ownerTag]] + [:len [/ipv6/firewall/filter/find where comment=$ownerTag]] + [:len [/ip/firewall/nat/find where comment=$ownerTag]] + [:len [/ip/address/find where comment=$ownerTag]]) > 0) do={ :error "Previous installation found" }
    :local rules4 [/ip/firewall/filter/find where dynamic=no and disabled=no]
    :local rules6 [/ipv6/firewall/filter/find where dynamic=no and disabled=no]
    :local natRules [/ip/firewall/nat/find where dynamic=no and disabled=no]
    :if (([:len $rules4] = 0) || ([:len $rules6] = 0) || ([:len $natRules] = 0)) do={ :error "Missing existing firewall anchors" }
    :local first4 [:pick $rules4 0]
    :local first6 [:pick $rules6 0]
    :local firstNat [:pick $natRules 0]
    /interface/bridge/add name=br-edge01 protocol-mode=none comment=$ownerTag
    /interface/veth/add name=veth-edge01 address=172.31.250.2/30 gateway=172.31.250.1 comment=$ownerTag
    /ip/firewall/filter/add chain=forward in-interface=br-edge01 out-interface=zerotier1 src-address=172.31.250.2 dst-address=$hubIP protocol=tcp dst-port=9443 connection-state=new,established action=accept place-before=$first4 comment=$ownerTag
    /ip/firewall/filter/add chain=forward in-interface=zerotier1 out-interface=br-edge01 src-address=$hubIP dst-address=172.31.250.2 protocol=tcp src-port=9443 connection-state=established action=accept place-before=$first4 comment=$ownerTag
    /ip/firewall/filter/add chain=forward in-interface=br-edge01 action=drop place-before=$first4 comment=$ownerTag
    /ip/firewall/filter/add chain=forward out-interface=br-edge01 action=drop place-before=$first4 comment=$ownerTag
    /ip/firewall/filter/add chain=input in-interface=br-edge01 action=drop place-before=$first4 comment=$ownerTag
    /ip/firewall/filter/add chain=output out-interface=br-edge01 action=drop place-before=$first4 comment=$ownerTag
    /ipv6/firewall/filter/add chain=forward in-interface=br-edge01 action=drop place-before=$first6 comment=$ownerTag
    /ipv6/firewall/filter/add chain=forward out-interface=br-edge01 action=drop place-before=$first6 comment=$ownerTag
    /ipv6/firewall/filter/add chain=input in-interface=br-edge01 action=drop place-before=$first6 comment=$ownerTag
    /ipv6/firewall/filter/add chain=output out-interface=br-edge01 action=drop place-before=$first6 comment=$ownerTag
    /ip/firewall/nat/add chain=srcnat src-address=172.31.250.2 dst-address=$hubIP protocol=tcp dst-port=9443 out-interface=zerotier1 action=masquerade place-before=$firstNat comment=$ownerTag
    /interface/bridge/port/add bridge=br-edge01 interface=veth-edge01 comment=$ownerTag
    /ip/address/add address=172.31.250.1/30 interface=br-edge01 comment=$ownerTag
    /container/mounts/add list=EDGE01_DATA src=$dataPath dst=/data comment=$ownerTag
    /container/add file=$imagePath interface=veth-edge01 root-dir=$rootPath mountlists=EDGE01_DATA name=tuya-edge01 start-on-boot=no logging=yes comment=$ownerTag
    :local edgeID [/container/find where name="tuya-edge01" and comment=$ownerTag]
    :if ([:len $edgeID] != 1) do={ :error "Container import failed" }
    :local ticks 0
    :while (([/container/get $edgeID stopped] != true) && ($ticks < 120)) do={ :delay 1s; :set ticks ($ticks + 1) }
    :if ([/container/get $edgeID stopped] != true) do={ :error "Extraction incomplete, inspect container" }
    :if ([/system/resource/get free-hdd-space] < 31457280) do={ :error "Less than 30 MiB reserve, stopped" }
    /container/start $edgeID
    :delay 8s
    :if ([/container/get $edgeID running] != true) do={ :error "Edge startup failed" }
    /container/set $edgeID start-on-boot=yes
    :put "Edge running. Verify fresh Seen and increasing Seq on Hub."
}
