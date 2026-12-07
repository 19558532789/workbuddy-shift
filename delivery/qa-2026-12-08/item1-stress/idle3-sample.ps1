$main=(Get-Process | Where-Object {$_.ProcessName -match 'workbuddy-shift-desktop'} | Select-Object -First 1).Id
$out='D:\workbuddy-shift\delivery\qa-2026-12-08\item1-stress\idle3-5min.csv'
'ts,pids,private_bytes,working_bytes,cpu_seconds' | Set-Content $out
$all=Get-CimInstance Win32_Process
function Desc($root){$ids=@($root);$changed=$true;while($changed){$changed=$false;foreach($p in $all){if($ids -contains $p.ParentProcessId -and $ids -notcontains $p.ProcessId){$ids+=$p.ProcessId;$changed=$true}}};$ids}
$prev=@{};$start=(Get-Date);$peak=0
for($i=0;$i -lt 31;$i++){
 $ids=Desc $main; $ps=Get-Process -Id $ids -ErrorAction SilentlyContinue
 $priv=($ps|Measure-Object PrivateMemorySize64 -Sum).Sum; $work=($ps|Measure-Object WorkingSet64 -Sum).Sum
 $cpu=0; foreach($p in $ps){$v=$p.TotalProcessorTime.TotalSeconds; if($prev.ContainsKey($p.Id)){$cpu+=[math]::Max(0,$v-$prev[$p.Id])}; $prev[$p.Id]=$v}
 if($priv -gt $peak){$peak=$priv}
 "$((Get-Date).ToString('HH:mm:ss')),$($ids -join '|'),$priv,$work,$([math]::Round($cpu,2))" | Add-Content $out
 Start-Sleep -Seconds 10
}
$elapsed=((Get-Date)-$start).TotalSeconds
$rows=Import-Csv $out
$avgCpu=($rows|Measure-Object cpu_seconds -Average).Average
"IDLE_SUMMARY main=$main peak_private=$peak avg_cpu_seconds_per_10s=$([math]::Round($avgCpu,2)) cpu_percent_total_machine=$([math]::Round($avgCpu/(10*24)*100,2)) elapsed_s=$([math]::Round($elapsed,1))"


