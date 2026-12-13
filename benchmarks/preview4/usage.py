"""Summarize one Cospan job locally without publishing the underlying transcript."""
import collections
import datetime as dt
import json
import sys
from pathlib import Path


def counts(status, events, calls):
    start = dt.datetime.fromisoformat(status['execution_started_at'].replace('Z', '+00:00'))
    end = dt.datetime.fromisoformat(status['finished_at'].replace('Z', '+00:00'))
    usage = status.get('usage') or {}
    if status['target'] == 'agy':
        items = {e['step_update']['step_index']: e['step_update']['step_type']
                 for e in events if e.get('event') == 'step_update'}
        kinds = collections.Counter(k for k in items.values() if k == 'tool')
    elif status['target'] == 'codex':
        items = {e['item']['id']: e['item']['type'] for e in events
                 if e.get('type') in ('item.started', 'item.completed')}
        kinds = collections.Counter(k for k in items.values()
                                    if k in ('command_execution', 'file_change', 'mcp_tool_call',
                                             'web_search', 'collab_tool_call', 'dynamic_tool_call'))
    else:
        raise ValueError('unexpected harness')
    total = usage.get('total_tokens')
    if total is None and 'input_tokens' in usage and 'output_tokens' in usage:
        total = usage['input_tokens'] + usage['output_tokens']
    return dict(model=status['model'], status=status['status'],
                wall_seconds=round((end-start).total_seconds(), 2),
                tokens=total, usage={k: v for k, v in usage.items()
                                    if k.endswith('_tokens') and isinstance(v, int)},
                agent_calls=sum(kinds.values()), by_type=dict(kinds),
                media_launches=len(calls), media_breakdown=dict(collections.Counter(
                    c['tool'] for c in calls)), nonzero_exits=sum(c['rc'] != 0 for c in calls))


def lines(path):
    return [json.loads(line) for line in Path(path).read_text().splitlines() if line.strip()]


if __name__ == '__main__':
    status, events, calls = sys.argv[1:]
    print(json.dumps(counts(json.loads(Path(status).read_text()), lines(events), lines(calls)),
                     indent=2))
