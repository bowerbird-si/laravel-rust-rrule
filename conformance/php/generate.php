<?php

// Runs every case in ../cases through rlanvin/php-rrule and writes ../fixtures/<group>.json with
// a provenance header plus ../fixtures/manifest.json.

declare(strict_types=1);

date_default_timezone_set('UTC');

require __DIR__ . '/vendor/autoload.php';

use RRule\RRule;
use RRule\RSet;

$casesDir = dirname(__DIR__) . '/cases';
$outDir = dirname(__DIR__) . '/fixtures';
@mkdir($outDir, 0o755, true);

// Remove stale fixture JSON files before regenerating.
foreach (glob($outDir . '/*.json') ?: [] as $stale) {
    @unlink($stale);
}

$installed = json_decode((string) file_get_contents(__DIR__ . '/vendor/composer/installed.json'), true, flags: JSON_THROW_ON_ERROR);
$versions = [];
foreach ($installed['packages'] ?? $installed as $package) {
    $versions[$package['name']] = $package['version'];
}
ksort($versions);

$caseFiles = glob($casesDir . '/*.json') ?: [];
sort($caseFiles);

$manifestFiles = [];
$totalCases = 0;

foreach ($caseFiles as $file) {
    $group = basename($file, '.json');
    $spec = json_decode((string) file_get_contents($file), true, flags: JSON_THROW_ON_ERROR);
    $out = [];
    foreach ($spec['cases'] as $case) {
        $out[] = ['id' => $case['id'], 'out' => dispatch($case)];
    }
    $fixture = [
        'generated_by' => [
            'generator' => 'conformance/php/generate.php',
            'php' => PHP_MAJOR_VERSION . '.' . PHP_MINOR_VERSION,
            'packages' => $versions,
        ],
        'group' => $group,
    ];
    if (isset($spec['provenance'])) {
        $fixture['provenance'] = $spec['provenance'];
    }
    $fixture['cases'] = $out;
    $outName = "$group.json";
    file_put_contents(
        "$outDir/$outName",
        json_encode($fixture, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE) . "\n"
    );
    $manifestFiles[$outName] = count($out);
    $totalCases += count($out);
}

$manifest = [
    'format_version' => 1,
    'generator' => 'conformance/php/generate.php',
    'php' => PHP_MAJOR_VERSION . '.' . PHP_MINOR_VERSION,
    'packages' => $versions,
    'total_cases' => $totalCases,
    'files' => $manifestFiles,
];
file_put_contents(
    "$outDir/manifest.json",
    json_encode($manifest, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE) . "\n"
);

function formatDt(DateTimeInterface $dt): string
{
    return $dt->format('Y-m-d\TH:i:sP');
}

function formatDtList(array $list): array
{
    return array_map('formatDt', $list);
}

function makeDateTime(mixed $spec): mixed
{
    if (is_array($spec) && isset($spec['datetime'])) {
        $tz = isset($spec['tz']) ? new DateTimeZone((string) $spec['tz']) : null;
        return new DateTime((string) $spec['datetime'], $tz);
    }
    return $spec;
}

function hydrateParts(array $parts): array
{
    foreach (['DTSTART', 'dtstart', 'UNTIL', 'until'] as $key) {
        if (array_key_exists($key, $parts)) {
            $parts[$key] = makeDateTime($parts[$key]);
        }
    }
    return $parts;
}

function buildRRule(array $case): RRule
{
    if (array_key_exists('input', $case)) {
        $dtstart = array_key_exists('dtstart', $case) ? makeDateTime($case['dtstart']) : null;
        return @new RRule($case['input'], $dtstart);
    }
    return @new RRule(hydrateParts($case['parts']));
}

function buildRSet(array $case): RSet
{
    $rset = array_key_exists('input', $case)
        ? @new RSet($case['input'], array_key_exists('dtstart', $case) ? makeDateTime($case['dtstart']) : null)
        : new RSet();

    foreach ($case['steps'] ?? [] as $step) {
        $action = $step['action'];
        switch ($action) {
            case 'add_rrule':
                $rset->addRRule(array_key_exists('input', $step) ? $step['input'] : hydrateParts($step['parts']));
                break;
            case 'add_exrule':
                $rset->addExRule(array_key_exists('input', $step) ? $step['input'] : hydrateParts($step['parts']));
                break;
            case 'add_nested_rset':
                $rset->addRRule(buildRSet($step['rset']));
                break;
            case 'add_nested_exset':
                $rset->addExRule(buildRSet($step['rset']));
                break;
            case 'add_date':
                $rset->addDate(makeDateTime($step['date']));
                break;
            case 'remove_date':
                $rset->removeDate(makeDateTime($step['date']));
                break;
            case 'clear_dates':
                $rset->clearDates();
                break;
            case 'add_exdate':
                $rset->addExDate(makeDateTime($step['date']));
                break;
            case 'remove_exdate':
                $rset->removeExDate(makeDateTime($step['date']));
                break;
            case 'clear_exdates':
                $rset->clearExDates();
                break;
            default:
                throw new RuntimeException("Unknown RSet step action: $action");
        }
    }

    return $rset;
}

function runQuery(RRule|RSet $target, array $query): array
{
    $method = $query['method'];
    return match ($method) {
        'get_occurrences' => [
            'ok' => true,
            'occurrences' => formatDtList($target->getOccurrences($query['limit'] ?? null)),
        ],
        'get_occurrences_between' => [
            'ok' => true,
            'occurrences' => formatDtList($target->getOccurrencesBetween(
                array_key_exists('begin', $query) && $query['begin'] !== null ? makeDateTime($query['begin']) : null,
                array_key_exists('end', $query) && $query['end'] !== null ? makeDateTime($query['end']) : null,
                $query['limit'] ?? null
            )),
        ],
        'get_occurrences_after' => [
            'ok' => true,
            'occurrences' => formatDtList($target->getOccurrencesAfter(
                makeDateTime($query['date']),
                (bool) ($query['inclusive'] ?? false),
                $query['limit'] ?? null
            )),
        ],
        'get_nth_occurrence_after' => [
            'ok' => true,
            'occurrence' => ($dt = $target->getNthOccurrenceAfter(makeDateTime($query['date']), $query['index'])) ? formatDt($dt) : null,
        ],
        'get_occurrences_before' => [
            'ok' => true,
            'occurrences' => formatDtList($target->getOccurrencesBefore(
                makeDateTime($query['date']),
                (bool) ($query['inclusive'] ?? false),
                $query['limit'] ?? null
            )),
        ],
        'get_nth_occurrence_before' => [
            'ok' => true,
            'occurrence' => ($dt = $target->getNthOccurrenceBefore(makeDateTime($query['date']), $query['index'])) ? formatDt($dt) : null,
        ],
        'get_nth_occurrence_from' => [
            'ok' => true,
            'occurrence' => ($dt = $target->getNthOccurrenceFrom(makeDateTime($query['date']), $query['index'])) ? formatDt($dt) : null,
        ],
        'occurs_at' => [
            'ok' => true,
            'occurs' => $target->occursAt(makeDateTime($query['date'])),
        ],
        'count' => [
            'ok' => true,
            'count' => count($target),
        ],
        'offset_get' => [
            'ok' => true,
            'occurrence' => ($dt = $target[$query['offset']]) ? formatDt($dt) : null,
        ],
        'offset_exists' => [
            'ok' => true,
            'exists' => isset($target[$query['offset']]),
        ],
        'finiteness' => [
            'ok' => true,
            'is_finite' => $target->isFinite(),
            'is_infinite' => $target->isInfinite(),
        ],
        default => throw new RuntimeException("Unknown query method: $method"),
    };
}

function dispatch(array $case): array
{
    $op = $case['op'];
    try {
        switch ($op) {
            case 'parse_rrule': {
                $rrule = buildRRule($case);
                $out = [
                    'ok' => true,
                    'rfc_string' => $rrule->rfcString(true),
                    'rfc_string_no_tz' => $rrule->rfcString(false),
                    'is_finite' => $rrule->isFinite(),
                    'is_infinite' => $rrule->isInfinite(),
                ];
                if (empty($case['skip_occurrences']) && (array_key_exists('limit', $case) || $rrule->isFinite())) {
                    $out['occurrences'] = formatDtList($rrule->getOccurrences($case['limit'] ?? null));
                }
                if (!empty($case['include_rule'])) {
                    $rule = $rrule->getRule();
                    $normalized = [];
                    foreach ($rule as $k => $v) {
                        if ($v instanceof DateTimeInterface) {
                            $normalized[$k] = formatDt($v);
                        } else {
                            $normalized[$k] = $v;
                        }
                    }
                    $out['rule'] = $normalized;
                }
                return $out;
            }
            case 'expand': {
                $rrule = buildRRule($case);
                return [
                    'ok' => true,
                    'occurrences' => formatDtList($rrule->getOccurrences($case['limit'] ?? null)),
                ];
            }
            case 'create_from_rfc_string': {
                $obj = @RRule::createFromRfcString($case['input'], (bool) ($case['force_rset'] ?? false));
                return [
                    'ok' => true,
                    'kind' => $obj instanceof RSet ? 'RSet' : 'RRule',
                    'occurrences' => formatDtList($obj->getOccurrences($case['limit'] ?? null)),
                ];
            }
            case 'parse_date': {
                $dt = RRule::parseDate(makeDateTime($case['input']));
                return [
                    'ok' => true,
                    'formatted' => formatDt($dt),
                    'timestamp' => $dt->getTimestamp(),
                ];
            }
            case 'rrule_query': {
                $rrule = buildRRule($case);
                return runQuery($rrule, $case['query']);
            }
            case 'rset': {
                $rset = buildRSet($case);
                if (isset($case['query'])) {
                    return runQuery($rset, $case['query']);
                }
                $out = [
                    'ok' => true,
                    'is_finite' => $rset->isFinite(),
                    'is_infinite' => $rset->isInfinite(),
                    'rrule_count' => count($rset->getRRules()),
                    'exrule_count' => count($rset->getExRules()),
                    'rdate_count' => count($rset->getDates()),
                    'exdate_count' => count($rset->getExDates()),
                    'occurrences' => formatDtList($rset->getOccurrences($case['limit'] ?? null)),
                ];
                return $out;
            }
            case 'human_readable': {
                $rrule = buildRRule($case);
                $opt = $case['options'] ?? [];
                $opt['use_intl'] = false;
                if (($opt['custom_formatter'] ?? null) === 'iso_date') {
                    unset($opt['custom_formatter']);
                    $opt['date_formatter'] = static fn (DateTimeInterface $d): string => $d->format('Y-m-d');
                }
                $text = @$rrule->humanReadable($opt);
                return [
                    'ok' => true,
                    'text' => $text,
                ];
            }
            default:
                throw new RuntimeException("Unknown case op: $op");
        }
    } catch (Throwable $e) {
        return [
            'ok' => false,
            'error_class' => get_class($e),
        ];
    }
}
