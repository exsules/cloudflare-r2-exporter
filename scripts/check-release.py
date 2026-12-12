"""Read-only preflight for the approved release job. Any uncertain lookup is fatal."""
from base64 import b64encode
from contextlib import closing
from http.client import HTTPSConnection
import json
from os import environ
import subprocess


version = environ['VERSION']
releases = subprocess.check_output([
    'gh', 'api', '--paginate', f"repos/{environ['GITHUB_REPOSITORY']}/releases?per_page=100",
    '--jq', '.[].tag_name',
], text=True)
if f'v{version}' in releases.splitlines():
    raise SystemExit(f'GitHub release v{version} already exists')

credentials = b64encode(f"{environ['GITHUB_ACTOR']}:{environ['GH_TOKEN']}".encode()).decode()
for target in (environ['IMAGE'], environ['CHART']):
    host, name = target.split('/', 1)
    if host != 'ghcr.io':
        raise SystemExit(f'Unexpected registry: {host}')
    with closing(HTTPSConnection(host, timeout=30)) as registry:
        registry.request('GET', f'/token?service=ghcr.io&scope=repository:{name}:pull,push',
                         headers={'Authorization': f'Basic {credentials}'})
        response = registry.getresponse()
        if response.status != 200:
            raise SystemExit(f'Cannot authenticate for {target}: HTTP {response.status}')
        token = json.load(response)['token']
        if not token:
            raise SystemExit(f'Missing registry token for {target}')
        # GET rather than HEAD: a generic 404 does not prove the tag is absent.
        registry.request('GET', f'/v2/{name}/manifests/{version}', headers={
            'Authorization': f'Bearer {token}',
            'Accept': 'application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, '
                      'application/vnd.docker.distribution.manifest.list.v2+json, '
                      'application/vnd.docker.distribution.manifest.v2+json',
        })
        response = registry.getresponse()
        if response.status == 200:
            raise SystemExit(f'{target}:{version} already exists')
        if response.status != 404:
            raise SystemExit(f'Cannot check {target}:{version}: HTTP {response.status}')
        errors = json.load(response)['errors']
        if len(errors) != 1 or errors[0]['code'] not in ('MANIFEST_UNKNOWN', 'NAME_UNKNOWN'):
            raise SystemExit(f'Cannot confirm absence of {target}:{version}')
