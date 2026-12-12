"""Exercise the release preflight without GitHub credentials or network access."""
from io import BytesIO
import json
from pathlib import Path
import runpy
import unittest
from unittest.mock import patch


def response(status, body):
    result = BytesIO(json.dumps(body).encode())
    result.status = status
    return result


def missing(code='MANIFEST_UNKNOWN'):
    return response(404, {'errors': [{'code': code}]})


@patch.dict('os.environ', VERSION='1.2.3', GITHUB_REPOSITORY='org/app', GITHUB_ACTOR='test',
            GH_TOKEN='test-only', IMAGE='ghcr.io/org/app', CHART='ghcr.io/org/charts/app')
class ReleaseChecks(unittest.TestCase):
    def check(self, *responses, releases='v1.2.2\n'):
        with patch('subprocess.check_output', return_value=releases), patch('http.client.HTTPSConnection') as conn:
            registry = conn.return_value
            registry.getresponse.side_effect = responses
            runpy.run_path(str(Path(__file__).with_name('check-release.py')))
            return [call.args[1] for call in registry.request.call_args_list]

    def token(self):
        return response(200, {'token': 'registry-token'})

    def test_both_targets_must_be_absent(self):
        paths = self.check(self.token(), missing('NAME_UNKNOWN'), self.token(), missing())
        self.assertEqual(paths[1::2], ['/v2/org/app/manifests/1.2.3', '/v2/org/charts/app/manifests/1.2.3'])

    def test_existing_artifacts(self):
        with self.assertRaisesRegex(SystemExit, 'GitHub release'):
            self.check(releases='v1.2.4\nv1.2.3\n')
        with self.assertRaisesRegex(SystemExit, 'org/app:1.2.3 already exists'):
            self.check(self.token(), response(200, {}))
        with self.assertRaisesRegex(SystemExit, 'org/charts/app:1.2.3 already exists'):
            self.check(self.token(), missing(), self.token(), response(200, {}))

    def test_uncertain_lookups_are_fatal(self):
        with self.assertRaisesRegex(SystemExit, 'authenticate'):
            self.check(response(403, {}))
        for failure in [response(401, {}), response(500, {}), missing('DENIED')]:
            with self.assertRaises(SystemExit):
                self.check(self.token(), missing(), self.token(), failure)


if __name__ == '__main__':
    unittest.main()
