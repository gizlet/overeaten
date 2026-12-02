$ErrorActionPreference = 'Stop'
$version = '26.3.1'
$archive = Join-Path $env:RUNNER_TEMP 'overeaten-mesa.7z'
Invoke-WebRequest "https://github.com/pal1000/mesa-dist-win/releases/download/$version/mesa3d-$version-release-msvc.7z" -OutFile $archive
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne '64E84CF13D67DD354640BF443ED0445E6A83AFD06A5729F0750B3744D633B3F1') { throw 'Unexpected Mesa checksum' }
$out = Join-Path $env:RUNNER_TEMP 'overeaten-mesa'
7z x $archive "-o$out" x64 -y | Out-Null
if ($LASTEXITCODE) { throw 'Could not extract Mesa' }
$gl = Join-Path $env:RUNNER_TEMP 'overeaten-gl'
New-Item -Force -ItemType Directory $gl | Out-Null
Get-ChildItem "$out/x64" -Include opengl32.dll,libgallium_wgl.dll,libglapi.dll -Recurse | Copy-Item -Destination $gl
if (-not (Test-Path "$gl/opengl32.dll")) { throw 'Missing test renderer' }
Add-Content $env:GITHUB_ENV "GIZLET_GL=$gl"
Add-Content $env:GITHUB_ENV 'GALLIUM_DRIVER=llvmpipe'
