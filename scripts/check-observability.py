"""Check the shipped JSON, rendered Operator resources and actual dashboard PromQL."""
import json
from pathlib import Path
import subprocess
import tempfile

import yaml

chart = Path('charts/cloudflare-r2-exporter')
values = ['--set-string', 'accountId=' + 'a' * 32]
features = ['--set', 'serviceMonitor.enabled=true,prometheusRule.enabled=true,dashboard.enabled=true',
            '--set-string', 'prometheusRule.overrides.R2AnalyticsStale.for=27m']


def render(args):
    subprocess.run(['helm', 'lint', '--strict', chart, *args], check=True)
    data = subprocess.check_output(['helm', 'template', 'r2', chart, '-n', 'demo', *args])
    return {doc['kind']: doc for doc in yaml.safe_load_all(data)}


base = render(values)
assert set(base) == {'Deployment', 'Service'}
assert not base['Deployment']['spec']['template']['spec']['automountServiceAccountToken']
full = render(values + features)
assert set(full) == set(base) | {'ServiceMonitor', 'PrometheusRule', 'ConfigMap'}
rules = full['PrometheusRule']['spec']
alerts = {r['alert']: r for r in rules['groups'][0]['rules']}
assert alerts['R2AnalyticsStale']['for'] == '27m'
assert all('r2_exporter="r2"' in r['expr'] for r in alerts.values())
dashboard = json.loads((chart / 'files/cloudflare-r2.json').read_text())
assert json.loads(full['ConfigMap']['data']['cloudflare-r2.json']) == dashboard
panels = dashboard['panels']
assert len({p['id'] for p in panels}) == len(panels)
queries = {}
for panel in panels:
    for target in panel.get('targets', []):
        assert target['datasource']['uid'] == '${datasource}'
        expr = target['expr']
        for key, value in {'$job': 'r2', '$instance': 'demo', '${bucket:regex}': '.*',
                           '${storage_class:regex}': '.*', '$window': '10m',
                           '$__range': '1d', '$standard_price': '0.015'}.items():
            expr = expr.replace(key, value)
        assert '$' not in expr
        queries[panel['title'], target['refId']] = expr

# Execute the scenario expressions themselves, not a second implementation of pricing.
labels = 'job="r2",instance="demo"'
inputs = [
    ('storage_bytes{bucket="one",storage_class="Standard"', '6000000000'),
    ('storage_bytes{bucket="two",storage_class="Standard"', '4000000001'),
    ('storage_bytes{bucket="two",storage_class="InfrequentAccess"', '1200000000'),
    ('collection_success{dataset="storage"', '1'),
    ('collection_success{dataset="operations"', '1'),
    ('collected_windows_total{dataset="operations"', '1+60'),
    ('skipped_windows_total{dataset="operations"', '0'),
    ('operations_total{operation_class="A",status="success",storage_class="Standard"', '0+2000'),
    ('operations_total{operation_class="B",status="success",storage_class="Standard"', '0+1000'),
    ('operations_total{operation_class="A",status="success",storage_class="InfrequentAccess"', '0+1000'),
    ('operations_total{operation_class="B",status="success",storage_class="InfrequentAccess"', '0+2000'),
    ('operations_total{operation_class="B",status="success",storage_class="unavailable"', '0+50000'),
]
expected = {'Standard · flat month': 0.015, 'Infrequent Access · flat month': 0.02,
            'Class A · Standard · 30-day pace': 4.5, 'Class B · Standard · 30-day pace': 0,
            'Class A · IA · 30-day pace': 9, 'Class B · IA · 30-day pace': 1.8}
tests = {'evaluation_interval': '1h', 'tests': [{
    'interval': '1h',
    'input_series': [{'series': 'cloudflare_r2_' + key + ',' + labels + '}',
                      'values': value + ('x25' if '+' in value else '+0x25')} for key, value in inputs],
    'promql_expr_test': [{'expr': queries[title, 'A'], 'eval_time': '25h',
                          'exp_samples': [{'labels': '{}', 'value': value}]} for title, value in expected.items()]
}]}
tests['tests'][0]['promql_expr_test'].append({
    'expr': queries['Class A · Standard · 30-day pace', 'A'], 'eval_time': '12h', 'exp_samples': []
})
with tempfile.TemporaryDirectory() as work:
    path = Path(work) / 'rules.yaml'
    rules['groups'].append({'name': 'dashboard', 'rules': [
        {'record': f'check:panel{i}', 'expr': query} for i, query in enumerate(queries.values())]})
    path.write_text(yaml.safe_dump(rules))
    subprocess.run(['promtool', 'check', 'rules', chart / 'files/alerts.yaml', path], check=True)
    path.write_text(yaml.safe_dump(tests))
    subprocess.run(['promtool', 'test', 'rules', path], check=True)
