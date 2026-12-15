import type {
    WorkerMessage,
    SimulatorSnapshot,
    RateHistoryPoint,
    GridState,
    WellState,
} from '../simulator-types';
import {
    getBenchmarkFamily,
    getBenchmarkVariantsForFamily,
    type BenchmarkSensitivityAxisKey,
} from '../catalog/benchmarkCases';
import { buildBenchmarkRunSpecs } from '../benchmarkRunModel';
import { CompositionalRunState } from '../compositional/runState';
import { isCompositionalCreate } from '../compositional/createPayload';
import {
    buildCompositionalRunRecord,
    compositionalWellState,
    toSpatialSnapshot,
    type CompositionalRunRecord,
} from '../compositional/runRecord';
import type {
    CompositionalCaseConfig,
    CompositionalCheckpoint,
} from '../compositional/types';
import {
    buildCreatePayloadForRun,
    buildRunResult,
    buildScenarioRunSpecs,
    coerceRunSpec,
    resolveRunComparisons,
    type RunResult,
    type RunSpec,
} from '../scenario/runModel';
import { buildSweepConfig } from '../buildCreatePayload';
import { cloneTerminationPolicy } from '../workers/terminationPolicy';
import { buildWarningPolicy, type AnalyticalStatus } from '../warningPolicy';
import { getScenario, getScenarioWithVariantParams, resolveCapabilities } from '../catalog/scenarios';
import type { ParameterStore } from './parameterStore.svelte';

// ---------- Types ----------

type HistoryEntry = SimulatorSnapshot;

type WorkerProfile = {
    batchMs: number;
    avgStepMs: number;
    simStepMs: number;
    extractMs: number;
    snapshotsSent: number;
};

type ProfileStats = {
    batchMs: number;
    avgStepMs: number;
    extractMs: number;
    renderApplyMs: number;
    snapshotsSent: number;
};

const EMPTY_PROFILE_STATS: ProfileStats = {
    batchMs: 0,
    avgStepMs: 0,
    extractMs: 0,
    renderApplyMs: 0,
    snapshotsSent: 0,
};

const MAX_HISTORY_ENTRIES = 300;

// ---------- Navigation interface (breaks circular dep) ----------

/** Minimal navigation surface RuntimeStore needs. Set via connectNavigation(). */
interface NavRef {
    maybySwitchToCustomSubCaseOnReinit(): boolean;
    readonly activeScenarioObject: ReturnType<typeof getScenario>;
    readonly isCustomMode: boolean;
    readonly isModified: boolean;
    readonly isPrerunScenario: boolean;
    readonly activeReferenceFamily: ReturnType<typeof getBenchmarkFamily>;
    restoreActiveReferenceBaseDisplay(): void;
    readonly analyticalStatus: AnalyticalStatus;
}

// ---------- Store ----------

class RuntimeStoreImpl {
    readonly #params!: ParameterStore;
    #nav: NavRef | null = null;

    /**
     * Compositional run state, sharing this store's worker.
     *
     * A plain class held in `$state`, which Svelte 5 deep-proxies, so mutations inside it are
     * reactive without it having to be a runes class — and unlike a runes class it is unit-tested
     * (`compositional/runState.test.ts`; this project's vitest has no Svelte plugin).
     */
    compositional = $state(new CompositionalRunState());

    constructor(params: ParameterStore) {
        this.#params = params;
    }

    connectNavigation(nav: NavRef): void {
        this.#nav = nav;
    }

    // ===== $state: Simulation Output / Runtime =====

    wasmReady = $state(false);
    simWorker: Worker | null = null;
    runCompleted = $state(false);
    workerRunning = $state(false);
    stopPending = $state(false);
    currentRunTotalSteps = $state(0);
    currentRunStepsCompleted = $state(0);
    referenceSweepRunning = $state(false);
    referenceSweepError = $state('');
    referenceTotalRuns = $state(0);
    referenceRunsCompleted = $state(0);
    referenceRunQueue = $state<RunSpec[]>([]);
    activeReferenceRunSpec: RunSpec | null = $state(null);
    referenceRunResults = $state<RunResult[]>([]);

    // Display data
    gridStateRaw: GridState | null = $state(null);
    wellStateRaw: WellState | null = $state(null);
    simTime = $state(0);
    rateHistory = $state<RateHistoryPoint[]>([]);
    runtimeWarning = $state('');
    solverWarning = $state('');
    runtimeError = $state('');
    convergenceHitCount = $state(0);
    convergenceHitCaseName = $state('');
    latestStepSolverWarning = $state('');
    referenceConvergenceWarnings = $state<string[]>([]);
    /**
     * Why compositional runs in the current set ended early, one line per case, already in the
     * reservoir vocabulary `describeCompositionalStop` produces.
     */
    compositionalStopMessages = $state<string[]>([]);
    vizRevision = $state(0);
    modelReinitNotice = $state('');
    modelNeedsReinit = $state(false);
    modelConfigSignature = $state('');

    // History / replay
    history = $state<HistoryEntry[]>([]);
    currentIndex = $state(-1);
    playing = $state(false);
    playSpeed = $state(2);
    playTimer: ReturnType<typeof setInterval> | null = null;

    // Profile
    profileStats: ProfileStats = $state({ ...EMPTY_PROFILE_STATS });
    lastCreateSignature = $state('');
    pendingAutoReinit = $state(false);

    // ===== $derived =====

    latestInjectionRate = $derived.by(() => {
        if (!Array.isArray(this.rateHistory) || this.rateHistory.length === 0) return 0;
        for (let i = this.rateHistory.length - 1; i >= 0; i--) {
            const q = Number(this.rateHistory[i]?.total_injection);
            if (Number.isFinite(q) && q > 0) return q;
        }
        return 0;
    });

    avgReservoirPressureSeries = $derived(
        this.rateHistory.map((point) => point.avg_reservoir_pressure ?? null),
    );

    avgWaterSaturationSeries = $derived(
        this.rateHistory.map((point) => point.avg_water_saturation ?? null),
    );

    replayTime = $derived(
        this.history.length > 0 && this.currentIndex >= 0 && this.currentIndex < this.history.length
            ? this.history[this.currentIndex].time
            : null,
    );

    referenceSweepProgressLabel = $derived.by(() => {
        if (this.referenceTotalRuns <= 0) return '';
        if (this.activeReferenceRunSpec) {
            const stepPart = this.currentRunTotalSteps > 0
                ? ` — ${this.currentRunStepsCompleted}/${this.currentRunTotalSteps} steps`
                : '';
            return `Case ${this.referenceRunsCompleted + 1}/${this.referenceTotalRuns}${stepPart}`;
        }
        return `${this.referenceRunsCompleted}/${this.referenceTotalRuns} done`;
    });

    // Scenario-first aliases used by product UI. Legacy reference names remain
    // for compatibility with library-reference workflows during migration.
    runSetRunning = $derived(this.referenceSweepRunning);
    runSetError = $derived(this.referenceSweepError);
    runSetTotal = $derived(this.referenceTotalRuns);
    runSetCompleted = $derived(this.referenceRunsCompleted);
    activeRunSpec = $derived(this.activeReferenceRunSpec);
    activeRunResults = $derived(this.referenceRunResults);
    runSetProgressLabel = $derived(this.referenceSweepProgressLabel);

    estimatedRunSeconds = $derived(
        Math.max(0, (Number(this.profileStats.avgStepMs || 0) * Number(this.#params.steps || 0)) / 1000),
    );

    longRunEstimate = $derived(this.estimatedRunSeconds > 10);

    warningPolicy = $derived.by(() => {
        return buildWarningPolicy({
            validationErrors: this.#params.validationErrors,
            validationWarnings: this.#params.validationWarnings,
            analyticalStatus: (this.#nav?.analyticalStatus ?? { level: 'ok', reason: '' }) as AnalyticalStatus,
            runtimeWarning: this.runtimeWarning,
            solverWarning: this.solverWarning,
            modelReinitNotice: this.modelReinitNotice,
            longRunEstimate: this.longRunEstimate,
            estimatedRunSeconds: this.estimatedRunSeconds,
        });
    });

    // ===== Internal Helpers =====

    formatConvergenceCaseWarning(label: string, count: number, partial = false): string {
        return `"${label}" (${count}×${partial ? ', partial' : ''})`;
    }

    buildConvergenceSummary(caseWarnings: string[]): string {
        return `Convergence issues — check charts for anomalies. Cases affected: ${caseWarnings.join(', ')}.`;
    }

    refreshConvergenceWarningDisplay(options: { includeActiveReferenceCase?: boolean } = {}) {
        const { includeActiveReferenceCase = false } = options;

        if (
            this.referenceSweepRunning ||
            this.activeReferenceRunSpec ||
            this.referenceConvergenceWarnings.length > 0
        ) {
            const warnings = [...this.referenceConvergenceWarnings];
            if (
                includeActiveReferenceCase &&
                this.activeReferenceRunSpec &&
                this.convergenceHitCount > 0
            ) {
                warnings.push(
                    this.formatConvergenceCaseWarning(
                        this.convergenceHitCaseName || this.activeReferenceRunSpec.label,
                        this.convergenceHitCount,
                        true,
                    ),
                );
            }

            this.solverWarning = warnings.length > 0
                ? this.buildConvergenceSummary(warnings)
                : '';
            return;
        }

        this.solverWarning = this.convergenceHitCount > 0
            ? `Convergence issue hit ${this.convergenceHitCount} time${this.convergenceHitCount === 1 ? '' : 's'} during the run — check charts for anomalies.`
            : '';
    }

    clearReferenceRunnerState(clearResults = true) {
        this.referenceSweepRunning = false;
        this.referenceSweepError = '';
        this.referenceTotalRuns = 0;
        this.referenceRunsCompleted = 0;
        this.referenceRunQueue = [];
        this.activeReferenceRunSpec = null;
        if (clearResults) {
            this.referenceRunResults = [];
        }
    }

    captureCurrentFinalSnapshot(): SimulatorSnapshot | null {
        if (this.gridStateRaw && this.wellStateRaw) {
            return {
                time: this.simTime,
                grid: this.gridStateRaw,
                wells: this.wellStateRaw,
            };
        }

        return this.history.length > 0 ? this.history[this.history.length - 1] : null;
    }

    hydrateRuntimeFromReferenceResult(result: RunResult) {
        this.stopPlaying();
        this.history = result.history ?? [];
        this.currentIndex = this.history.length > 0 ? this.history.length - 1 : -1;
        this.gridStateRaw = result.finalSnapshot?.grid ?? null;
        this.wellStateRaw = result.finalSnapshot?.wells ?? null;
        this.simTime = result.finalSnapshot?.time ?? Number(result.rateHistory.at(-1)?.time ?? 0);
        this.rateHistory = result.rateHistory ?? [];
        this.runCompleted = true;
        this.currentRunTotalSteps = 0;
        this.currentRunStepsCompleted = 0;
        if (this.history.length > 0) {
            this.applyHistoryIndex(this.history.length - 1);
        }
    }

    finalizeActiveReferenceRun(compositional?: CompositionalRunRecord) {
        if (!this.activeReferenceRunSpec) return null;

        const result = buildRunResult({
            spec: this.activeReferenceRunSpec,
            rateHistory: this.rateHistory,
            history: this.history,
            finalSnapshot: this.captureCurrentFinalSnapshot(),
            compositional,
        });

        this.referenceRunResults = resolveRunComparisons([
            ...this.referenceRunResults,
            result,
        ]);
        this.referenceRunsCompleted += 1;
        this.activeReferenceRunSpec = null;
        return result;
    }

    startQueuedReferenceRun(): boolean {
        if (!this.simWorker) return false;

        const [nextSpec, ...remaining] = this.referenceRunQueue;
        if (!nextSpec) return false;

        this.referenceRunQueue = remaining;
        this.activeReferenceRunSpec = nextSpec;
        this.referenceSweepError = '';

        const savedSteps = this.#params.steps;
        const savedDeltaTDays = this.#params.delta_t_days;
        // Apply case params to parameter store only (no runtime reset needed — we create fresh below).
        this.#params.applyParamValues(nextSpec.params as Record<string, any>);
        this.#params.steps = savedSteps;
        this.#params.delta_t_days = savedDeltaTDays;

        // Reset display state for the new reference run.
        this.stopPlaying();
        this.history = [];
        this.currentIndex = -1;
        this.gridStateRaw = null;
        this.wellStateRaw = null;
        this.rateHistory = [];
        this.runCompleted = false;
        this.simTime = 0;
        this.modelNeedsReinit = false;
        this.modelReinitNotice = '';
        this.pendingAutoReinit = false;
        this.runtimeError = '';
        this.convergenceHitCount = 0;
        this.convergenceHitCaseName = nextSpec.label;
        this.latestStepSolverWarning = '';
        this.refreshConvergenceWarningDisplay();
        this.currentRunTotalSteps = nextSpec.steps;
        this.currentRunStepsCompleted = 0;

        const payload = buildCreatePayloadForRun(nextSpec);
        this.lastCreateSignature = JSON.stringify(payload);
        this.#post({ type: 'create', payload });
        if (isCompositionalCreate(payload)) {
            // Same queue, same spec, the compositional engine's own run message. Its snapshots
            // land in `this.compositional`; `#onCompositionalMessage` finalizes the case.
            this.workerRunning = true;
            this.compositional.markRunning();
            this.#post({
                type: 'compositionalRun',
                payload: {
                    steps: nextSpec.steps,
                    dtDays: nextSpec.deltaTDays,
                    snapshotEvery: nextSpec.historyInterval,
                    terminationPolicy: nextSpec.terminationPolicy ?? undefined,
                },
            });
            return true;
        }
        this.#post({
            type: 'run',
            payload: {
                steps: nextSpec.steps,
                deltaTDays: nextSpec.deltaTDays,
                historyInterval: nextSpec.historyInterval,
                chunkYieldInterval: 1,
            },
        });

        return true;
    }

    runReferenceSpecs(specs: Array<RunSpec | Record<string, any>>): boolean {
        if (!this.#nav?.activeReferenceFamily) {
            this.runtimeError = 'Reference runs are only available when a library reference case is active.';
            return false;
        }
        if (!this.wasmReady || !this.simWorker) {
            this.runtimeError = 'WASM not ready yet.';
            return false;
        }
        if (this.workerRunning || this.referenceSweepRunning) return false;
        if (!Array.isArray(specs) || specs.length === 0) {
            this.runtimeError = 'No reference runs are available for the selected family.';
            return false;
        }

        this.clearReferenceRunnerState(true);
        this.referenceSweepRunning = true;
        this.referenceTotalRuns = specs.length;
        this.referenceRunQueue = specs.map((spec) => coerceRunSpec(spec));
        this.runtimeError = '';
        this.runtimeWarning = '';
        this.referenceConvergenceWarnings = [];
        return this.startQueuedReferenceRun();
    }

    runActiveReferenceBase(): boolean {
        const family = this.#nav?.activeReferenceFamily ?? null;
        if (!family) {
            this.runtimeError = 'Select a library reference before running the reference set.';
            return false;
        }
        return this.runReferenceSpecs(buildBenchmarkRunSpecs(family));
    }

    runActiveReferenceSensitivityAxis(axis: BenchmarkSensitivityAxisKey): boolean {
        const family = this.#nav?.activeReferenceFamily ?? null;
        if (!family) {
            this.runtimeError = 'Select a library reference before running a sensitivity set.';
            return false;
        }

        const variants = getBenchmarkVariantsForFamily(family.key).filter(
            (variant) => variant.axis === axis,
        );
        if (variants.length === 0) {
            this.runtimeError = `No ${axis} variants are available for the selected reference family.`;
            return false;
        }

        return this.runReferenceSpecs(buildBenchmarkRunSpecs(family, variants));
    }

    runActiveReferenceSelection(variantKeys: string[] = []): boolean {
        const family = this.#nav?.activeReferenceFamily ?? null;
        if (!family) {
            this.runtimeError = 'Select a library reference before running the reference set.';
            return false;
        }

        if (!Array.isArray(variantKeys) || variantKeys.length === 0) {
            return this.runActiveReferenceBase();
        }

        const variantMap = new Map(
            getBenchmarkVariantsForFamily(family.key).map((variant) => [variant.variantKey, variant]),
        );
        const selectedVariants = variantKeys
            .map((variantKey) => variantMap.get(variantKey) ?? null)
            .filter((variant): variant is NonNullable<typeof variant> => Boolean(variant));

        if (selectedVariants.length === 0) {
            this.runtimeError = 'Select at least one sensitivity variant before running the reference set.';
            return false;
        }

        return this.runReferenceSpecs(buildBenchmarkRunSpecs(family, selectedVariants));
    }

    // ===== Playback Controls =====

    stopPlaying() {
        this.playing = false;
        if (this.playTimer) {
            clearInterval(this.playTimer);
            this.playTimer = null;
        }
    }

    applyHistoryIndex(idx: number) {
        if (idx < 0 || idx >= this.history.length) return;
        this.currentIndex = idx;
        const entry = this.history[idx];
        this.gridStateRaw = entry.grid;
        this.wellStateRaw = entry.wells;
        this.simTime = entry.time;
    }

    play() {
        if (this.history.length === 0) return;
        if (this.playTimer) { clearInterval(this.playTimer); this.playTimer = null; }
        this.playing = true;
        this.playTimer = setInterval(() => {
            this.next();
            if (this.currentIndex >= this.history.length - 1) this.stopPlaying();
        }, 1000 / this.playSpeed);
    }

    togglePlay() {
        if (this.playing) this.stopPlaying();
        else this.play();
    }

    next() {
        if (this.history.length === 0) return;
        this.currentIndex = Math.min(this.history.length - 1, this.currentIndex + 1);
        this.applyHistoryIndex(this.currentIndex);
    }

    prev() {
        if (this.history.length === 0) return;
        this.currentIndex = Math.max(0, this.currentIndex - 1);
        this.applyHistoryIndex(this.currentIndex);
    }

    // ===== Simulation State Management =====

    resetSimulationState(options: {
        clearErrors?: boolean; clearWarnings?: boolean; resetProfile?: boolean; bumpViz?: boolean;
    } = {}) {
        const { clearErrors = false, clearWarnings = false, resetProfile = false, bumpViz = false } = options;
        this.stopPlaying();
        this.history = [];
        this.currentIndex = -1;
        this.gridStateRaw = null;
        this.wellStateRaw = null;
        this.simTime = 0;
        this.rateHistory = [];
        this.runCompleted = false;
        if (resetProfile) this.profileStats = { ...EMPTY_PROFILE_STATS };
        if (clearErrors) this.runtimeError = '';
        if (clearWarnings) this.runtimeWarning = '';
        if (bumpViz) this.vizRevision += 1;
    }

    resetModelAndVisualizationState(stopWorker = true, showReinitNotice = false) {
        this.stopPlaying();
        if (stopWorker && this.simWorker && this.workerRunning) {
            this.#post({ type: 'stop' });
        }
        this.history = [];
        this.currentIndex = -1;
        this.gridStateRaw = null;
        this.wellStateRaw = null;
        this.rateHistory = [];
        this.runCompleted = false;
        this.simTime = 0;
        this.runtimeWarning = '';
        this.runtimeError = '';
        if (showReinitNotice) {
            this.modelNeedsReinit = true;
            this.modelReinitNotice = 'Model reset required after input changes.';
        }
        this.vizRevision += 1;
    }

    pushHistoryEntry(entry: HistoryEntry) {
        this.history = [...this.history, entry];
        if (this.history.length > MAX_HISTORY_ENTRIES) {
            const overflow = this.history.length - MAX_HISTORY_ENTRIES;
            this.history = this.history.slice(overflow);
            this.currentIndex = Math.max(0, this.currentIndex - overflow);
        }
        this.currentIndex = this.history.length - 1;
    }

    updateProfileStats(profile: Partial<WorkerProfile> = {}, renderApplyMs = 0) {
        this.profileStats = {
            batchMs: Number(profile.batchMs ?? this.profileStats.batchMs ?? 0),
            avgStepMs: Number(profile.avgStepMs ?? profile.simStepMs ?? this.profileStats.avgStepMs ?? 0),
            extractMs: Number(profile.extractMs ?? this.profileStats.extractMs ?? 0),
            renderApplyMs,
            snapshotsSent: Number(profile.snapshotsSent ?? this.profileStats.snapshotsSent ?? 0),
        };
    }

    applyWorkerState(message: SimulatorSnapshot) {
        const renderStart = performance.now();
        this.gridStateRaw = message.grid;
        this.wellStateRaw = message.wells;
        this.simTime = message.time;
        if (Array.isArray(message.rateHistory)) {
            this.rateHistory = message.rateHistory;
        } else if (Array.isArray(message.rateHistoryDelta) && message.rateHistoryDelta.length > 0) {
            this.rateHistory = [...this.rateHistory, ...message.rateHistoryDelta];
        }
        const newSolverWarning = message.solverWarning || '';
        if (newSolverWarning && !this.latestStepSolverWarning) {
            // new convergence hit (rising edge)
            this.convergenceHitCount += 1;
        }
        this.latestStepSolverWarning = newSolverWarning;
        this.refreshConvergenceWarningDisplay({ includeActiveReferenceCase: true });
        if (message.recordHistory) {
            this.pushHistoryEntry({ time: message.time, grid: message.grid, wells: message.wells });
        }
        if (message.stepIndex !== undefined && this.currentRunTotalSteps > 0) {
            this.currentRunStepsCompleted = message.stepIndex + 1;
        }
        this.updateProfileStats(message.profile, performance.now() - renderStart);
    }

    // ===== Worker Communication =====

    handleWorkerMessage(event: MessageEvent<WorkerMessage>) {
        const message = event.data;
        if (!message) return;

        // Compositional messages are handled by their own state and never touch the black-oil
        // fields below. `handleMessage` declines anything that is not its own, so this forwards
        // everything and changes nothing for a black-oil run.
        if (this.compositional.handleMessage(message)) {
            this.#onCompositionalMessage(message);
            return;
        }

        if (message.type === 'ready') {
            this.wasmReady = true;
            this.initSimulator({ silent: true });
            return;
        }
        if (message.type === 'runStarted') {
            this.runtimeError = '';
            this.workerRunning = true;
            return;
        }
        if (message.type === 'state') {
            this.applyWorkerState(message as unknown as SimulatorSnapshot);
            return;
        }
        if (message.type === 'batchComplete') {
            this.workerRunning = false;
            this.stopPending = false;
            this.runCompleted = true;
            this.currentRunTotalSteps = 0;
            this.currentRunStepsCompleted = 0;
            this.updateProfileStats(message.profile, this.profileStats.renderApplyMs);
            this.applyHistoryIndex(this.history.length - 1);
            if (this.referenceSweepRunning && this.activeReferenceRunSpec) {
                if (this.convergenceHitCount > 0) {
                    this.referenceConvergenceWarnings = [
                        ...this.referenceConvergenceWarnings,
                        this.formatConvergenceCaseWarning(this.convergenceHitCaseName, this.convergenceHitCount),
                    ];
                }
                this.latestStepSolverWarning = '';
                this.finalizeActiveReferenceRun();
                if (this.referenceRunQueue.length > 0) {
                    this.refreshConvergenceWarningDisplay();
                    this.startQueuedReferenceRun();
                } else {
                    this.referenceSweepRunning = false;
                    this.#nav?.restoreActiveReferenceBaseDisplay();
                    this.refreshConvergenceWarningDisplay();
                    this.runtimeWarning = '';
                }
                return;
            }
            if (this.pendingAutoReinit) {
                this.pendingAutoReinit = false;
                const reinitialized = this.initSimulator({ silent: true });
                this.latestStepSolverWarning = '';
                this.solverWarning = '';
                this.runtimeWarning = reinitialized
                    ? 'Inputs changed. Model reset to step 0.'
                    : this.runtimeWarning;
            } else {
                this.latestStepSolverWarning = '';
                this.refreshConvergenceWarningDisplay();
                if (message.terminationSummary) {
                    this.runtimeWarning = String(message.terminationSummary);
                }
            }
            return;
        }
        if (message.type === 'stopped') {
            // A warning from a step after the batch's last snapshot arrives here, not on a state.
            if ('solverWarning' in message && message.solverWarning && !this.latestStepSolverWarning) {
                this.convergenceHitCount += 1;
            }
            this.workerRunning = false;
            this.stopPending = false;
            this.runCompleted = true;
            if (this.referenceSweepRunning || this.activeReferenceRunSpec) {
                this.referenceSweepRunning = false;
                this.referenceRunQueue = [];
                this.activeReferenceRunSpec = null;
                this.currentRunTotalSteps = 0;
                this.currentRunStepsCompleted = 0;
                if ('profile' in message && message.profile) {
                    this.updateProfileStats(message.profile, this.profileStats.renderApplyMs);
                }
                this.#nav?.restoreActiveReferenceBaseDisplay();
                if (this.convergenceHitCount > 0) {
                    this.referenceConvergenceWarnings = [
                        ...this.referenceConvergenceWarnings,
                        this.formatConvergenceCaseWarning(this.convergenceHitCaseName, this.convergenceHitCount, true),
                    ];
                }
                this.latestStepSolverWarning = '';
                this.refreshConvergenceWarningDisplay();
                this.runtimeWarning = `Reference run set stopped after ${this.referenceRunsCompleted} completed run(s).`;
                return;
            }
            if (this.pendingAutoReinit) {
                this.pendingAutoReinit = false;
                const reinitialized = this.initSimulator({ silent: true });
                this.latestStepSolverWarning = '';
                this.solverWarning = '';
                this.runtimeWarning = reinitialized
                    ? 'Inputs changed during the run. Model reset to step 0.'
                    : this.runtimeWarning;
                return;
            }
            this.latestStepSolverWarning = '';
            this.refreshConvergenceWarningDisplay();
            this.runtimeWarning = message.reason === 'user'
                ? `Simulation stopped after ${Number(message.completedSteps ?? 0)} step(s).`
                : 'No running simulation to stop.';
            this.currentRunTotalSteps = 0;
            this.currentRunStepsCompleted = 0;
            if ('profile' in message && message.profile) {
                this.updateProfileStats(message.profile, this.profileStats.renderApplyMs);
            }
            this.applyHistoryIndex(this.history.length - 1);
            return;
        }
        if (message.type === 'warning') {
            this.runtimeWarning = String(message.message ?? 'Simulation warning');
            return;
        }
        if (message.type === 'error') {
            this.workerRunning = false;
            this.stopPending = false;
            console.error('Simulation worker error:', message.message);
            this.runtimeError = String(message.message ?? 'Simulation error');
            if (this.referenceSweepRunning || this.activeReferenceRunSpec) {
                this.referenceSweepError = this.runtimeError;
                this.referenceSweepRunning = false;
                this.referenceRunQueue = [];
                this.activeReferenceRunSpec = null;
                this.#nav?.restoreActiveReferenceBaseDisplay();
            }
            if (this.pendingAutoReinit) this.pendingAutoReinit = false;
        }
    }

    /**
     * Run-set bookkeeping for a compositional case, after `this.compositional` has taken the
     * message. Mirrors the black-oil `state` / `batchComplete` / `stopped` handling: progress per
     * report step, then finalize the case and start the next one.
     */
    #onCompositionalMessage(message: WorkerMessage): void {
        if (message.type === 'compositionalState') {
            if (!message.config && this.currentRunTotalSteps > 0 && message.stepIndex !== undefined) {
                this.currentRunStepsCompleted = message.stepIndex + 1;
            }
            return;
        }
        if (message.type !== 'compositionalStopped') return;

        this.workerRunning = false;
        this.stopPending = false;
        this.runCompleted = true;
        this.currentRunTotalSteps = 0;
        this.currentRunStepsCompleted = 0;
        const spec = this.activeReferenceRunSpec;
        if (!this.referenceSweepRunning || !spec) return;

        if (message.reason === 'user') {
            // As for a black-oil set: a stop ends the set and the case in flight is not kept.
            this.referenceSweepRunning = false;
            this.referenceRunQueue = [];
            this.activeReferenceRunSpec = null;
            this.#nav?.restoreActiveReferenceBaseDisplay();
            this.runtimeWarning = `Run set stopped after ${this.referenceRunsCompleted} completed run(s).`;
            return;
        }

        const config = this.compositional.config;
        if (!config) return;
        const record = buildCompositionalRunRecord({
            config: $state.snapshot(config) as typeof config,
            // Detached from the reactive state, which the next case's create resets.
            snapshots: $state.snapshot(this.compositional.snapshots) as typeof this.compositional.snapshots,
            stop: {
                reason: message.reason === 'failed' ? 'failed' : 'completed',
                message: message.message,
                completedSteps: message.completedSteps,
                ...(message.terminationSummary
                    ? { terminationSummary: message.terminationSummary }
                    : {}),
            },
        });
        // The 3D view and the spatial profile read the black-oil per-cell vocabulary; the record's
        // own snapshots stay the source for everything compositional. Per-snapshot wells carry the
        // flowing BHP, which changes over a rate-controlled run.
        this.history = record.snapshots.map((snapshot) =>
            toSpatialSnapshot(snapshot, compositionalWellState(config, snapshot)),
        );
        this.currentIndex = this.history.length - 1;
        this.simTime = record.snapshots.at(-1)?.time_days ?? 0;
        if (message.reason === 'failed' || message.terminationSummary) {
            // The partial run is kept: where it got to is the useful part of a failure or an
            // early stop, and a queued set needs one line per case rather than only the last.
            this.compositionalStopMessages = [
                ...this.compositionalStopMessages,
                `${spec.label}: ${message.message}`,
            ];
        }
        this.finalizeActiveReferenceRun(record);
        if (this.referenceRunQueue.length > 0) {
            this.startQueuedReferenceRun();
            return;
        }
        this.referenceSweepRunning = false;
        this.#nav?.restoreActiveReferenceBaseDisplay();
        this.runtimeWarning = this.compositionalStopMessages.join(' ');
    }

    /**
     * Single choke point for every worker post.
     *
     * Anything reachable from a `$state` declaration is a deep reactive proxy,
     * and structured cloning rejects proxies with a DataCloneError. Snapshotting
     * here detaches the whole message, so callers can pass store-derived values
     * without each one having to remember to copy. Do not call
     * `simWorker.postMessage` directly.
     */
    #post(message: Record<string, unknown>): void {
        this.simWorker?.postMessage($state.snapshot(message));
    }

    // ===== Compositional runs =====
    //
    // A separate state object sharing this worker. See `compositional/runState.ts` for why the two
    // are not merged.

    /** Create a compositional case. Replaces whatever run the worker was holding. */
    createCompositional(config: CompositionalCaseConfig): void {
        this.compositional.reset();
        this.#post({
            type: 'create',
            payload: { fluidModel: 'compositional', compositional: config },
        });
    }

    /**
     * Advance a compositional case. `snapshotEvery` throttles how often a state is posted.
     *
     * `terminationPolicy` is optional and belongs to the **caller** (the run queue passes the
     * scenario's policy): without it the batch runs to `steps`. A restored case evaluates it the
     * same way because it travels with the run request, not with the case.
     */
    runCompositional(options: {
        steps: number;
        dtDays: number;
        snapshotEvery?: number;
        /** Carried with the run, so a restored case still evaluates its scenario policy. */
        terminationPolicy?: RunSpec['terminationPolicy'];
    }): void {
        this.compositional.markRunning();
        this.#post({ type: 'compositionalRun', payload: options });
    }

    stopCompositional(): void {
        this.#post({ type: 'compositionalStop' });
    }

    requestCompositionalCheckpoint(): void {
        this.#post({ type: 'compositionalCheckpoint' });
    }

    restoreCompositional(checkpoint: CompositionalCheckpoint): void {
        this.compositional.reset();
        this.#post({ type: 'compositionalRestore', payload: { checkpoint } });
    }

    setupWorker() {
        this.simWorker = new Worker(
            new URL('../workers/sim.worker.ts', import.meta.url),
            { type: 'module' },
        );
        this.simWorker.onmessage = (event) => this.handleWorkerMessage(event);
        this.simWorker.onerror = (event) => {
            this.workerRunning = false;
            this.runtimeError = `Worker error: ${event.message || 'Unknown worker failure'}`;
        };
        this.simWorker.onmessageerror = () => {
            this.workerRunning = false;
            this.runtimeError = 'Worker message deserialization failed. Reset the model and retry.';
        };
        this.#post({ type: 'init' });
    }

    dispose() {
        this.stopPlaying();
        if (this.simWorker) {
            this.#post({ type: 'dispose' });
            this.simWorker.terminate();
            this.simWorker = null;
        }
    }

    // ===== Simulator Init / Run =====

    /**
     * Build the full simulator create payload: core params + scenario-specific
     * sweep config and termination policy from the active scenario.
     */
    buildCreatePayload() {
        const payload = this.#params.buildCorePayload();
        const sc = this.#nav?.activeScenarioObject ?? null;
        const isCustomMode = this.#nav?.isCustomMode ?? false;
        if (sc && !isCustomMode) {
            const resolved = resolveCapabilities(sc.capabilities);
            if (resolved.showSweepPanel && resolved.sweepGeometry) {
                payload.sweepConfig = buildSweepConfig(payload, resolved.sweepGeometry);
            }
            payload.terminationPolicy = cloneTerminationPolicy(sc.terminationPolicy);
        }
        return payload;
    }

    initSimulator(options: { runAfterInit?: boolean; silent?: boolean } = {}): boolean {
        const { runAfterInit = false, silent = false } = options;
        // Prerun-artifacts scenarios ship precomputed — there is no live worker
        // run to initialize.
        if (this.#nav?.isPrerunScenario) return false;
        if (!this.wasmReady || !this.simWorker) {
            if (!silent) this.runtimeError = 'WASM not ready yet.';
            return false;
        }
        const validWellLocations =
            Number.isInteger(this.#params.injectorI) && Number.isInteger(this.#params.injectorJ) &&
            Number.isInteger(this.#params.producerI) && Number.isInteger(this.#params.producerJ) &&
            this.#params.injectorI >= 0 && this.#params.injectorI < this.#params.nx &&
            this.#params.injectorJ >= 0 && this.#params.injectorJ < this.#params.ny &&
            this.#params.producerI >= 0 && this.#params.producerI < this.#params.nx &&
            this.#params.producerJ >= 0 && this.#params.producerJ < this.#params.ny;
        if (!validWellLocations) {
            if (!silent) this.runtimeError = 'Invalid well location.';
            return false;
        }
        if (this.#params.hasValidationErrors) {
            if (!silent) this.runtimeError = 'Input validation failed.';
            return false;
        }
        const switchedToCustomSubCase = this.#nav?.maybySwitchToCustomSubCaseOnReinit() ?? false;
        this.history = [];
        this.currentIndex = -1;
        this.runCompleted = false;
        this.modelNeedsReinit = false;
        this.modelReinitNotice = '';
        this.runtimeError = '';
        this.runtimeWarning = '';
        if (switchedToCustomSubCase) {
            this.runtimeWarning = 'Library case modified. Reset as a custom case.';
        }
        this.vizRevision += 1;
        const payload = this.buildCreatePayload();
        this.#post({ type: 'create', payload });
        this.lastCreateSignature = JSON.stringify(payload);
        this.pendingAutoReinit = false;
        if (runAfterInit) this.runSteps();
        return true;
    }

    runSimulationBatch(batchSteps: number, batchHistoryInterval: number) {
        if (this.modelNeedsReinit) {
            const initialized = this.initSimulator({ silent: true });
            if (!initialized) return;
        }

        if (!this.simWorker || this.workerRunning) return;
        if (this.#params.hasValidationErrors) {
            this.runtimeError = 'Input validation failed. Resolve highlighted fields before running.';
            return;
        }
        this.workerRunning = true;
        this.currentRunTotalSteps = batchSteps;
        this.currentRunStepsCompleted = 0;
        this.runtimeError = '';
        this.referenceConvergenceWarnings = [];
        this.convergenceHitCount = 0;
        this.convergenceHitCaseName = '';
        this.latestStepSolverWarning = '';
        this.refreshConvergenceWarningDisplay();
        this.runtimeWarning = this.longRunEstimate
            ? `Estimated run: ${this.estimatedRunSeconds.toFixed(1)}s. You can stop at any time.`
            : this.runtimeWarning;
        this.#post({
            type: 'run',
            payload: {
                steps: batchSteps,
                deltaTDays: this.#params.delta_t_days,
                historyInterval: batchHistoryInterval,
                chunkYieldInterval: 1,
            },
        });
    }

    stepOnce() { this.runSimulationBatch(1, 1); }

    runSteps() {
        if (this.#nav?.isPrerunScenario) return;
        // The interactive step loop is the black-oil engine's. A compositional case always runs
        // through the scenario run set, which needs at least one case to run.
        const scenarioKey = this.#nav?.activeScenarioObject?.key;
        if (scenarioKey && isCompositionalCreate(this.buildCreatePayload())) {
            if (!this.runScenarioSet(scenarioKey, null, []) && !this.runtimeError) {
                this.runtimeError = 'Select at least one case to run.';
            }
            return;
        }
        this.runSimulationBatch(
            this.#params.steps,
            this.#params.userHistoryInterval ?? this.#params.defaultHistoryInterval,
        );
    }

    stopRun() {
        if (this.simWorker) {
            this.stopPending = true;
            this.#post({ type: 'stop' });
        }
    }

    // ===== Config Diff Detection =====

    checkConfigDiff() {
        const nextSignature = this.#params.buildModelResetKey();
        if (!this.modelConfigSignature) { this.modelConfigSignature = nextSignature; return; }
        if (nextSignature === this.modelConfigSignature) return;
        this.modelConfigSignature = nextSignature;
        if (this.#params.skipNextAutoModelReset) { this.#params.skipNextAutoModelReset = false; return; }
        if (this.wasmReady && this.simWorker && (this.#nav?.isModified ?? false) && this.lastCreateSignature) {
            this.resetSimulationState({ clearErrors: true, clearWarnings: false, resetProfile: true, bumpViz: true });
            if (this.workerRunning) {
                this.pendingAutoReinit = true;
                this.runtimeWarning = 'Inputs changed during the run. Stopping and resetting…';
                this.stopRun();
            } else {
                const reinitialized = this.initSimulator({ silent: true });
                this.runtimeWarning = reinitialized ? 'Inputs changed. Model reset to step 0.' : this.runtimeWarning;
            }
            return;
        }
        this.resetModelAndVisualizationState(true, true);
    }

    // ===== Scenario Sweep =====

    buildScenarioSweepSpecs(
        scenarioKey: string,
        dimensionKey: string | null,
        variantKeys: string[],
    ): RunSpec[] {
        return buildScenarioRunSpecs({
            scenarioKey,
            dimensionKey,
            variantKeys,
            stepsOverride: this.#params.hasUserStepsOverride ? Number(this.#params.steps) : null,
            deltaTDaysOverride: this.#params.hasUserDeltaTDaysOverride ? Number(this.#params.delta_t_days) : null,
        });
    }

    runScenarioSet(scenarioKey: string, dimensionKey: string | null, variantKeys: string[]): boolean {
        if (this.#nav?.isPrerunScenario) return false;
        if (!this.wasmReady || !this.simWorker) {
            this.runtimeError = 'WASM not ready yet.';
            return false;
        }
        if (this.workerRunning || this.referenceSweepRunning) return false;

        const specs = this.buildScenarioSweepSpecs(scenarioKey, dimensionKey, variantKeys);
        if (specs.length === 0) return false;

        this.clearReferenceRunnerState(true);
        this.referenceSweepRunning = true;
        this.referenceTotalRuns = specs.length;
        this.referenceRunQueue = specs.map((spec) => coerceRunSpec(spec));
        this.runtimeError = '';
        this.runtimeWarning = '';
        this.compositionalStopMessages = [];
        return this.startQueuedReferenceRun();
    }

    runScenarioSweep(scenarioKey: string, dimensionKey: string, variantKeys: string[]): boolean {
        return this.runScenarioSet(scenarioKey, dimensionKey, variantKeys);
    }
}

// ---------- Factory ----------

export function createRuntimeStore(params: ParameterStore) {
    return new RuntimeStoreImpl(params);
}

export type RuntimeStore = InstanceType<typeof RuntimeStoreImpl>;
