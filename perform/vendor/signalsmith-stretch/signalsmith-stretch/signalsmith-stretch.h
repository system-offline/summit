#ifndef SIGNALSMITH_STRETCH_H
#define SIGNALSMITH_STRETCH_H

#include "signalsmith-linear/stft.h" // https://github.com/Signalsmith-Audio/linear

#include <vector>
#include <array>
#include <algorithm>
#include <functional>
#include <random>
#include <limits>
#include <type_traits>

namespace signalsmith { namespace stretch {

namespace _impl {
	template<bool conjugateSecond=false, typename V>
	static std::complex<V> mul(const std::complex<V> &a, const std::complex<V> &b) {
		return conjugateSecond ? std::complex<V>{
			b.real()*a.real() + b.imag()*a.imag(),
				b.real()*a.imag() - b.imag()*a.real()
		} : std::complex<V>{
			a.real()*b.real() - a.imag()*b.imag(),
			a.real()*b.imag() + a.imag()*b.real()
		};
	}
	template<typename V>
	static V norm(const std::complex<V> &a) {
		V r = a.real(), i = a.imag();
		return r*r + i*i;
	}
}

template<typename Sample=float, class RandomEngine=void>
struct SignalsmithStretch {
	static constexpr size_t version[3] = {1, 3, 1};

	SignalsmithStretch() : randomEngine(std::random_device{}()) {}
	SignalsmithStretch(long seed) : randomEngine(seed) {}
	
	int blockSamples() const {
		return int(stft.blockSamples());
	}
	int intervalSamples() const {
		return int(stft.defaultInterval());
	}
	int inputLatency() const {
		return int(stft.analysisLatency());
	}
	int outputLatency() const {
		return int(stft.synthesisLatency() + _splitComputation*stft.defaultInterval());
	}
	
	// [Summit] `productWeight`: how much of a full overlap the output is assumed to have already. The
	// default fades the first ~50 ms in; a small value plays the first block at full level.
	void reset(Sample productWeight=0.1) {
		stft.reset(productWeight);
		if (_splitComputation) {
			stashedInput = stft.input;
			stashedOutput = stft.output;
		}
		
		prevInputOffset = -1;
		aheadActive = false;
		clearBands();
		silenceCounter = 0;
		didSeek = false;
		blockProcess = {};
		freqEstimateWeighted = freqEstimateWeight = 0;
	}

	// [Summit] Carry on exactly as `other` would from here. Both configured the same, without
	// splitComputation; nothing is allocated (every buffer already has its size).
	void copyState(const SignalsmithStretch &other) {
		stft.input = other.stft.input;
		stft.output = other.stft.output;
		prevInputOffset = other.prevInputOffset;
		didSeek = other.didSeek;
		seekTimeFactor = other.seekTimeFactor;
		silenceFirst = other.silenceFirst;
		silenceCounter = other.silenceCounter;
		// What one block leaves for the next (see the end of `blockStep()`). The rest is scratch space, and so is all of a
		// block computed ahead: this one computes it when it's due, with the same result.
		prevR = other.prevR; prevI = other.prevI;
		outputR = other.outputR; outputI = other.outputI;
		predEnergy = other.predEnergy;
		inputEnergy = other.inputEnergy;
		aheadActive = false;
		aheadPause = other.aheadPause; aheadLastPause = other.aheadLastPause;
		blockProcess = other.blockProcess;
		randomEngine = other.randomEngine;
		freqMultiplier = other.freqMultiplier;
		freqTonalityLimit = other.freqTonalityLimit;
		formantCompensation = other.formantCompensation;
		formantMultiplier = other.formantMultiplier;
		invFormantMultiplier = other.invFormantMultiplier;
		formantBaseFreq = other.formantBaseFreq;
		freqEstimateWeighted = other.freqEstimateWeighted;
		freqEstimateWeight = other.freqEstimateWeight;
		freqEstimate = other.freqEstimate;
	}

	// Configures using a default preset
	void presetDefault(int nChannels, Sample sampleRate, bool splitComputation=false) {
		configure(nChannels, sampleRate*0.12, sampleRate*0.03, splitComputation);
	}
	void presetCheaper(int nChannels, Sample sampleRate, bool splitComputation=true) {
		configure(nChannels, sampleRate*0.1, sampleRate*0.04, splitComputation);
	}

	// Manual setup
	void configure(int nChannels, int blockSamples, int intervalSamples, bool splitComputation=false) {
		_splitComputation = splitComputation;
		channels = nChannels;
		// [Summit] Room for the input of the next block while the last one's is still there: see `aheadWanted()`.
		maxAhead = splitComputation ? 0 : 2*intervalSamples;
		aheadActive = false;
		stft.configure(channels, channels, blockSamples, intervalSamples + 1 + maxAhead);
		stft.setInterval(intervalSamples, stft.kaiser);
		stft.reset(0.1);
		stashedInput = stft.input;
		stashedOutput = stft.output;
		tmpBuffer.resize(blockSamples + intervalSamples);
		blockTime.assign(channels*stft.fftSamples(), 0);

		bands = int(stft.bands());
		bandStride = size_t(bands) + 2*bandPad;
		clearBands();
		
		peaks.reserve(bands/2);
		energy.resize(bands);
		smoothedEnergy.resize(bands);
		outputMap.resize(bands);
		predEnergy.assign(channels*bandStride, 0);
		workEnergy.assign(channels*bandStride, 0);
		predR.assign(channels*bandStride, 0);
		predI.assign(channels*bandStride, 0);
		for (auto *v : {&shortR, &shortI, &longR, &longI, &upShortR, &upShortI, &upLongR, &upLongI}) v->assign(channels*bandStride, 0);
		for (auto *v : {&tmpA, &tmpB, &tmpC, &tmpD, &mapFrac}) v->assign(bandStride, 0);
		mapLow.assign(bandStride, 0);

		blockProcess = {};
		formantMetric.resize(bands + 2);
	}

	/// Frequency multiplier, and optional tonality limit (as multiple of sample-rate)
	void setTransposeFactor(Sample multiplier, Sample tonalityLimit=0) {
		aheadActive = false;
		freqMultiplier = multiplier;
		if (tonalityLimit > 0) {
			freqTonalityLimit = tonalityLimit/std::sqrt(multiplier); // compromise between input and output limits
		} else {
			freqTonalityLimit = 1;
		}
		customFreqMap = nullptr;
	}
	void setTransposeSemitones(Sample semitones, Sample tonalityLimit=0) {
		setTransposeFactor(std::pow(2, semitones/12), tonalityLimit);
	}
	// Sets a custom frequency map - should be monotonically increasing
	void setFreqMap(std::function<Sample(Sample)> inputToOutput) {
		aheadActive = false;
		customFreqMap = inputToOutput;
	}

	void setFormantFactor(Sample multiplier, bool compensatePitch=false) {
		aheadActive = false;
		formantMultiplier = multiplier;
		invFormantMultiplier = 1/multiplier;
		formantCompensation = compensatePitch;
	}
	void setFormantSemitones(Sample semitones, bool compensatePitch=false) {
		setFormantFactor(std::pow(2, semitones/12), compensatePitch);
	}
	// Rough guesstimate of the fundamental frequency, used for formant analysis. 0 means attempting to detect the pitch
	void setFormantBase(Sample baseFreq=0) {
		formantBaseFreq = baseFreq;
	}

	// Provide previous input ("pre-roll"), without affecting the speed calculation.  You should ideally feed it one block-length + one interval
	template<class Inputs>
	void seek(Inputs &&inputs, int inputSamples, double playbackRate) {
		aheadActive = false;
		tmpBuffer.resize(0);
		tmpBuffer.resize(stft.blockSamples() + stft.defaultInterval());

		int startIndex = std::max<int>(0, inputSamples - int(tmpBuffer.size())); // start position in input
		int padStart = int(tmpBuffer.size() + startIndex) - inputSamples; // start position in tmpBuffer

		Sample totalEnergy = 0;
		for (int c = 0; c < channels; ++c) {
			auto &&inputChannel = inputs[c];
			for (int i = startIndex; i < inputSamples; ++i) {
				Sample s = inputChannel[i];
				totalEnergy += s*s;
				tmpBuffer[i - startIndex + padStart] = s;
			}
			
			stft.writeInput(c, tmpBuffer.size(), tmpBuffer.data());
		}
		stft.moveInput(tmpBuffer.size());
		if (totalEnergy >= noiseFloor) {
			silenceCounter = 0;
			silenceFirst = true;
		}
		didSeek = true;
		seekTimeFactor = (playbackRate*stft.defaultInterval() > 1) ? 1/playbackRate : stft.defaultInterval();
	}
	
	// [Summit] Working ahead. Every interval a whole block is analysed, predicted and synthesised at once. A caller who
	// knows its next input (a player with the track in memory) can have that done bit by bit between `.process()`
	// calls instead, without any delay: it says what the input up to the next block will be, and `.process()` checks
	// that this is what it then gets. If not (or if nothing was said), the block is computed there and then, as
	// always. The output is the same bit for bit either way.

	/// Output samples before the next block, or -1 if there's nothing to do ahead.
	int samplesToBlock() const {
		if (!maxAhead || didSeek || silenceCounter >= 2*stft.blockSamples() || blockProcess.samplesSinceLast > stft.defaultInterval()) return -1;
		if (formantMultiplier != 1 || formantCompensation) return -1; // (keeps state from block to block)
		return int(stft.defaultInterval() - blockProcess.samplesSinceLast);
	}
	/// The next block comes after `inputSamples` more input, and `calls` calls of `.workAhead()`. Returns how many of them it hasn't been told yet, and the
	/// place of the first of those in `offset`. If the answer isn't what it was, starts again,
	/// but not with little time left: several of these catching up at once would cost more than one block when it's due.
	int aheadWanted(int inputSamples, int calls, int &offset) {
		if (!aheadActive || aheadEnd != inputTotal + inputSamples) {
			if (calls < aheadMinCalls || aheadPause > 0) return -1; // (what's there may still turn out right)
			aheadActive = false;
			int inputInterval = inputSamples - prevInputOffset;
			// (Very slow playback uses random numbers: only in their turn.)
			if (inputSamples < 0 || inputSamples > maxAhead || inputInterval <= 0 || stft.defaultInterval() > maxCleanStretch*inputInterval) return -1;
			aheadActive = true;
			aheadEnd = inputTotal + inputSamples;
			aheadKnown = inputTotal;
			startBlock(inputInterval);
		}
		aheadKnown = std::max(aheadKnown, inputTotal);
		offset = int(aheadKnown - inputTotal);
		return int(aheadEnd - aheadKnown);
	}
	/// Takes the next `inputSamples` of what was wanted, and does this call's share of the work if `calls` more like it
	/// (this one included) come before the block.
	template<class Inputs>
	void workAhead(Inputs &&inputs, int inputSamples, int calls) {
		if (!aheadActive) return;
		size_t offset = size_t(aheadKnown - inputTotal);
		inputSamples = std::min<int>(inputSamples, int(aheadEnd - aheadKnown));
		if (inputSamples > 0) {
			tmpBuffer.resize(inputSamples);
			for (int c = 0; c < channels; ++c) {
				auto &&inputChannel = inputs[c];
				for (int i = 0; i < inputSamples; ++i) tmpBuffer[i] = inputChannel[i];
				stft.writeInput(c, offset, inputSamples, tmpBuffer.data());
			}
			aheadKnown += inputSamples;
		}
		size_t end = blockProcess.steps - 1 - channels; // all but adding it to the output
		size_t left = end - std::min(end, blockProcess.step);
		size_t share = (left + std::max(calls, 1) - 1)/std::max(calls, 1);
		for (; share > 0; --share) {
			bool past = blockProcess.reanalysePrev && blockProcess.step < size_t(channels);
			if (aheadKnown + (past ? stft.defaultInterval() : 0) < aheadEnd) return; // needs input we don't know yet
			blockStep(blockProcess.step++, size_t(aheadEnd - inputTotal));
		}
	}

	template<class Inputs, class Outputs>
	void process(Inputs &&inputs, int inputSamples, Outputs &&outputs, int outputSamples) {
#ifdef SIGNALSMITH_STRETCH_PROFILE_PROCESS_START
		SIGNALSMITH_STRETCH_PROFILE_PROCESS_START(inputSamples, outputSamples);
#endif
		int prevCopiedInput = 0;
		auto copyInput = [&](int toIndex){

			int length = std::min<int>(int(stft.blockSamples() + stft.defaultInterval()), toIndex - prevCopiedInput);
			tmpBuffer.resize(length);
			int offset = toIndex - length;
			for (int c = 0; c < channels; ++c) {
				auto &&inputBuffer = inputs[c];
				for (int i = 0; i < length; ++i) {
					tmpBuffer[i] = inputBuffer[i + offset];
				}
				if (aheadActive) { // is it what we were told?
					size_t told = aheadKnown > inputTotal ? size_t(aheadKnown - inputTotal) : 0;
					if (offset != prevCopiedInput || stft.inputDiffers(c, std::min<size_t>(told, length), tmpBuffer.data())) aheadFailed();
				}
				stft.writeInput(c, length, tmpBuffer.data());
			}
			stft.moveInput(length);
			inputTotal += toIndex - prevCopiedInput;
			prevCopiedInput = toIndex;
		};

		Sample totalEnergy = 0;
		for (int c = 0; c < channels; ++c) {
			auto &&inputChannel = inputs[c];
			for (int i = 0; i < inputSamples; ++i) {
				Sample s = inputChannel[i];
				totalEnergy += s*s;
			}
		}

		if (totalEnergy < noiseFloor) {
			if (silenceCounter >= 2*stft.blockSamples()) {
				if (silenceFirst) { // first block of silence processing
					silenceFirst = false;
					aheadActive = false;
					//stft.reset();
					blockProcess = {};
					for (auto *v : {&prevR, &prevI, &outputR, &outputI, &inputEnergy}) {
						for (auto &x : *v) x = 0;
					}
				}
			
				if (inputSamples > 0) {
					// copy from the input, wrapping around if needed
					for (int outputIndex = 0; outputIndex < outputSamples; ++outputIndex) {
						int inputIndex = outputIndex%inputSamples;
						for (int c = 0; c < channels; ++c) {
							outputs[c][outputIndex] = inputs[c][inputIndex];
						}
					}
				} else {
					for (int c = 0; c < channels; ++c) {
						auto &&outputChannel = outputs[c];
						for (int outputIndex = 0; outputIndex < outputSamples; ++outputIndex) {
							outputChannel[outputIndex] = 0;
						}
					}
				}

				// Store input in history buffer
				copyInput(inputSamples);
				return;
			} else {
				silenceCounter += inputSamples;
			}
		} else {
			silenceCounter = 0;
			silenceFirst = true;
		}
		
		int outputIndex = 0;
		while (outputIndex < outputSamples) {
			bool newBlock = blockProcess.samplesSinceLast >= stft.defaultInterval();
			if (newBlock) {
				blockProcess.samplesSinceLast = 0;
				
				// Time to process a spectrum!  Where should it come from in the input?
				int inputOffset = std::round(outputIndex*Sample(inputSamples)/outputSamples);
				int inputInterval = inputOffset - prevInputOffset;
				prevInputOffset = inputOffset;
				
				copyInput(inputOffset);
				if (_splitComputation) {
					stashedInput = stft.input; // save the input state, since that's what we'll analyse later ([Summit] unsplit: we do it now)
					stashedOutput = stft.output; // save the current output, and read from it
					stft.moveOutput(stft.defaultInterval()); // the actual input jumps forward in time by one interval, ready for the synthesis
				}

				// [Summit] Computed ahead, and with the input we were told: only the rest is left to do
				bool ready = aheadActive && aheadEnd == inputTotal && !didSeek;
				aheadActive = false;
				if (ready && aheadKnown >= aheadEnd) aheadLastPause = 1;
				if (aheadPause > 0) --aheadPause;
				if (!ready) startBlock(inputInterval);
				didSeek = false;
			}
			
			size_t processToStep = newBlock ? blockProcess.steps : 0;
			if (_splitComputation) {
				Sample processRatio = Sample(blockProcess.samplesSinceLast + 1)/stft.defaultInterval();
				processToStep = std::min<size_t>(blockProcess.steps, (blockProcess.steps + 0.999f)*processRatio);
			}
			
			while (blockProcess.step < processToStep) {
				size_t step = blockProcess.step++;
#ifdef SIGNALSMITH_STRETCH_PROFILE_PROCESS_STEP
				SIGNALSMITH_STRETCH_PROFILE_PROCESS_STEP(step, blockProcess.steps);
#endif
				blockStep(step, 0);
			}
#ifdef SIGNALSMITH_STRETCH_PROFILE_PROCESS_ENDSTEP
			SIGNALSMITH_STRETCH_PROFILE_PROCESS_ENDSTEP();
#endif

			// [Summit] All the output up to the next block at once (split: the steps go sample by sample)
			int length = 1;
			if (!_splitComputation) length = int(std::min<size_t>(outputSamples - outputIndex, stft.defaultInterval() - blockProcess.samplesSinceLast));
			blockProcess.samplesSinceLast += length;
			if (_splitComputation) stashedOutput.swap(stft.output);
			tmpBuffer.resize(length);
			for (int c = 0; c < channels; ++c) {
				auto &&outputChannel = outputs[c];
				stft.readOutput(c, length, tmpBuffer.data());
				for (int i = 0; i < length; ++i) outputChannel[outputIndex + i] = tmpBuffer[i];
			}
			stft.moveOutput(length);
			if (_splitComputation) stashedOutput.swap(stft.output);
			outputIndex += length;
		}
		
		copyInput(inputSamples);
		prevInputOffset -= inputSamples;
#ifdef SIGNALSMITH_STRETCH_PROFILE_PROCESS_END
		SIGNALSMITH_STRETCH_PROFILE_PROCESS_END();
#endif
	}

	// Read the remaining output, providing no further input.  `outputSamples` should ideally be at least `.outputLatency()`
	template<class Outputs>
	void flush(Outputs &&outputs, int outputSamples) {
		int plainOutput = std::min<int>(outputSamples, int(stft.blockSamples()));
		int foldedBackOutput = std::min<int>(outputSamples, int(stft.blockSamples()) - plainOutput);
		stft.finishOutput(1);
		for (int c = 0; c < channels; ++c) {
			tmpBuffer.resize(plainOutput);
			stft.readOutput(c, plainOutput, tmpBuffer.data());
			auto &&outputChannel = outputs[c];
			for (int i = 0; i < plainOutput; ++i) {
				// TODO: plain output should be gain-
				outputChannel[i] = tmpBuffer[i];
			}
			tmpBuffer.resize(foldedBackOutput);
			stft.readOutput(c, plainOutput, foldedBackOutput, tmpBuffer.data());
			for (int i = 0; i < foldedBackOutput; ++i) {
				outputChannel[outputSamples - 1 - i] -= tmpBuffer[i];
			}
		}
		stft.reset(0.1);

		// Reset the phase-vocoder stuff, so the next block gets a fresh start
		for (int c = 0; c < channels; ++c) {
			for (int b = 0; b < bands; ++b) {
				channelOf(prevR, c)[b] = channelOf(prevI, c)[b] = 0;
				channelOf(outputR, c)[b] = channelOf(outputI, c)[b] = 0;
			}
		}
	}

	template<class Inputs, class Outputs>
	bool exact(Inputs &&inputs, int inputSamples, Outputs &&outputs, int outputSamples) {
		if (outputSamples < outputLatency()*2) return false; // too short for this

		struct ZeroPaddedInput {
			Inputs &inputs;
			int offset, length;
			
			struct Channel {
				ZeroPaddedInput &zpi;
				int channel;
				
				Sample operator[](int i) {
					if (zpi.offset + i < zpi.length) return zpi.inputs[channel][zpi.offset + i];
					return 0;
				}
			};
			
			Channel operator[](int c){
				return {*this, c};
			}
		} zpi{inputs, inputLatency(), inputSamples};
		seek(inputs, inputLatency(), Sample(inputSamples)/outputSamples); // start positioned on the centre of the input
		process(zpi, inputSamples, outputs, outputSamples);
				
		// Fold the first bit of the input back onto itself
		for (int c = 0; c < channels; ++c) {
			auto &&channel = outputs[c];
			for (int i = 0; i < std::min<int>(outputSamples - outputLatency(), outputLatency()); ++i) {
				channel[i + outputLatency()] -= channel[outputLatency() - 1 - i];
			}
		}
		// Shuffle everything along to compensate for output latency
		for (int c = 0; c < channels; ++c) {
			auto &&channel = outputs[c];
			for (int i = 0; i < outputSamples - outputLatency(); ++i) {
				channel[i] = channel[i + outputLatency()];
			}
		}

		struct OffsetOutput {
			Outputs &outputs;
			int offset;
			
			struct Channel {
				OffsetOutput &oo;
				int channel;
				
				decltype(outputs[0][0]) operator[](int i) {
					return oo.outputs[channel][oo.offset + i];
				}
			};
			
			Channel operator[](int c){
				return {*this, c};
			}
		} oo{outputs, outputSamples - outputLatency()};
		// Get the final chunk - extra output is already folded back as part of this
		flush(oo, outputLatency());
		return true;
	}

private:
	bool _splitComputation = false;

	// [Summit] Working ahead: positions count all input since the start
	int maxAhead = 0;
	static constexpr int aheadMinCalls = 8; // a block isn't started with fewer calls left to spread it over
	// While the input keeps turning out different (somebody rides a stem's level), working ahead is wasted: it pauses
	// for 2 blocks, then 4, up to 16, until a block comes out right.
	int aheadPause = 0, aheadLastPause = 1;
	void aheadFailed() {
		if (!aheadActive) return;
		aheadActive = false;
		aheadLastPause = std::min(aheadLastPause*2, 16);
		aheadPause = aheadLastPause + 1; // (this one too)
	}
	bool aheadActive = false;
	unsigned long long inputTotal = 0, aheadKnown = 0, aheadEnd = 0;
	std::vector<Sample> blockTime; // each channel's synthesised block, until it's added to the output

	// Plans the steps for a block whose input is `inputInterval` after the last one's
	void startBlock(int inputInterval) {
		blockProcess.step = 0;
		blockProcess.steps = 0; // how many processing steps this block will have
		blockProcess.newSpectrum = didSeek || (inputInterval > 0);
		blockProcess.mappedFrequencies = customFreqMap || freqMultiplier != 1;
		blockProcess.reanalysePrev = false;
		if (blockProcess.newSpectrum) {
			// make sure the previous input is the correct distance in the past (give or take 1 sample)
			blockProcess.reanalysePrev = didSeek || std::abs(inputInterval - int(stft.defaultInterval())) > 1;
			if (blockProcess.reanalysePrev) blockProcess.steps += stft.analyseSteps();

			// analyse a new input
			blockProcess.steps += stft.analyseSteps();
		}
		
		blockProcess.processFormants = formantMultiplier != 1 || (formantCompensation && blockProcess.mappedFrequencies);

		blockProcess.timeFactor = didSeek ? seekTimeFactor : stft.defaultInterval()/std::max<Sample>(1, inputInterval);

		updateProcessSpectrumSteps();
		blockProcess.steps += processSpectrumSteps;

		blockProcess.steps += channels + 1 + channels;
	}

	// One step of the block. [Summit] Up to the last `1 + channels`, they only write scratch space, so that a block
	// computed ahead can be dropped. `samplesAhead`: how much of the block's input `stft` hasn't moved over yet.
	void blockStep(size_t step, size_t samplesAhead) {
		if (blockProcess.newSpectrum) {
			if (blockProcess.reanalysePrev) {
				// analyse past input
				if (step < stft.analyseSteps()) {
					if (_splitComputation) stashedInput.swap(stft.input);
					stft.analyseStep(step, stft.defaultInterval(), channelOf(turnedR, step), channelOf(turnedI, step), samplesAhead);
					if (_splitComputation) stashedInput.swap(stft.input);
					return;
				}
				step -= stft.analyseSteps();
			}

			// Analyse latest (stashed) input
			if (step < stft.analyseSteps()) {
				if (_splitComputation) stashedInput.swap(stft.input);
				stft.analyseStep(step, 0, channelOf(inputR, step), channelOf(inputI, step), samplesAhead);
				if (_splitComputation) stashedInput.swap(stft.input);
				return;
			}
			step -= stft.analyseSteps();
		}

		if (step < processSpectrumSteps) {
			processSpectrum(step);
			return;
		}
		step -= processSpectrumSteps;

		if (step < size_t(channels)) {
			stft.synthesiseBlock(channelOf(workR, step), channelOf(workI, step), blockTime.data() + step*stft.fftSamples());
			return;
		}
		step -= channels;

		if (step-- == 0) {
			// The block is final: what the next one starts from
			outputR.swap(workR);
			outputI.swap(workI);
			prevR.swap(inputR);
			prevI.swap(inputI);
			predEnergy.swap(workEnergy);
			return;
		}
		stft.synthesiseAdd(step, blockTime.data() + step*stft.fftSamples());
	}

	struct {
		size_t samplesSinceLast = std::numeric_limits<size_t>::max();
		size_t steps = 0;
		size_t step = 0;
		
		bool newSpectrum = false;
		bool reanalysePrev = false;
		bool mappedFrequencies = false;
		bool processFormants = false;
		Sample timeFactor;
	} blockProcess;

	using Complex = std::complex<Sample>;
	static constexpr Sample noiseFloor{1e-15};
	static constexpr Sample maxCleanStretch{2}; // time-stretch ratio before we start randomising phases
	size_t silenceCounter = 0;
	bool silenceFirst = true;

	Sample freqMultiplier = 1, freqTonalityLimit = 0.5;
	std::function<Sample(Sample)> customFreqMap = nullptr;
	
	bool formantCompensation = false; // compensate for pitch/freq change
	Sample formantMultiplier = 1, invFormantMultiplier = 1;

	using STFT = signalsmith::linear::DynamicSTFT<Sample, false, true>;
	STFT stft;
	typename STFT::Input stashedInput;
	typename STFT::Output stashedOutput;
	
	std::vector<Sample> tmpBuffer;

	int channels = 0, bands = 0;
	int prevInputOffset = -1;
	bool didSeek = false;
	Sample seekTimeFactor = 1;

	Sample bandToFreq(Sample b) const {
		return stft.binToFreq(b);
	}
	Sample freqToBand(Sample f) const {
		return stft.freqToBin(f);
	}
	
	// [Summit] The bands, as one array per value (each channel's bands side by side, `bandStride` apart), so that the
	// arithmetic below vectorises. Zeros on both sides of every channel stand for the bands outside the spectrum. The
	// maths (operations, their order, which of them are fused) is upstream's: the output is the same bit for bit.
	static constexpr size_t bandPad = 4;
	size_t bandStride = 0;
	// The last block's: its input spectrum, its output, and the energy that was predicted for it
	std::vector<Sample> prevR, prevI, outputR, outputI, predEnergy;
	// This block's: input, output, energy, and the input one interval before it (from the last block, or analysed again)
	std::vector<Sample> inputR, inputI, workR, workI, workEnergy, turnedR, turnedI;
	std::vector<Sample> inputEnergy;
	Sample * channelOf(std::vector<Sample> &v, size_t channel) {
		return v.data() + channel*bandStride + bandPad;
	}
	void clearBands() {
		for (auto *v : {&inputR, &inputI, &prevR, &prevI, &outputR, &outputI, &workR, &workI, &turnedR, &turnedI, &inputEnergy}) v->assign(channels*bandStride, 0);
	}

	// Splits fractional band positions into the band below and the rest
	static void splitPositions(int bands, const Sample * SIGNALSMITH_RESTRICT position, int * SIGNALSMITH_RESTRICT low, Sample * SIGNALSMITH_RESTRICT frac) {
		for (int b = 0; b < bands; ++b) {
			int l = std::floor(position[b]);
			frac[b] = position[b] - l;
			// Out of range either way reads zeros
			l = l < -2 ? -2 : l;
			low[b] = l > bands ? bands : l;
		}
	}
	// Calls fn(start, end, offset) for each run of bands whose lower bands are consecutive: low[b] = b + offset
	template<class Fn>
	static void consecutiveRuns(int bands, const int *low, Fn &&fn) {
		int start = 0;
		while (start < bands) {
			int offset = low[start] - start, end = start + 1;
			while (end + 8 <= bands) {
				int differs = 0;
				for (int i = 0; i < 8; ++i) differs |= (low[end + i] - (end + i)) ^ offset;
				if (differs) break;
				end += 8;
			}
			while (end < bands && low[end] - end == offset) ++end;
			fn(start, end, offset);
			start = end;
		}
	}
	static void readFractional(int bands, const int *low, const Sample *frac, const Sample *fromR, const Sample *fromI, Sample *toR, Sample *toI) {
		consecutiveRuns(bands, low, [=](int start, int end, int offset) {
			const Sample * SIGNALSMITH_RESTRICT f = frac, * SIGNALSMITH_RESTRICT r = fromR + offset, * SIGNALSMITH_RESTRICT i = fromI + offset;
			Sample * SIGNALSMITH_RESTRICT outR = toR, * SIGNALSMITH_RESTRICT outI = toI;
#pragma clang loop vectorize(assume_safety)
			for (int b = start; b < end; ++b) {
				Sample stepR = (r[b + 1] - r[b])*f[b], stepI = (i[b + 1] - i[b])*f[b]; // (own statements: not fused, as upstream)
				outR[b] = r[b] + stepR;
				outI[b] = i[b] + stepI;
			}
		});
	}
	// {toR, toI} = a*conj(b)
	static void multiplyConj(int start, int end, const Sample * SIGNALSMITH_RESTRICT aR, const Sample * SIGNALSMITH_RESTRICT aI, const Sample * SIGNALSMITH_RESTRICT bR, const Sample * SIGNALSMITH_RESTRICT bI, Sample * SIGNALSMITH_RESTRICT toR, Sample * SIGNALSMITH_RESTRICT toI) {
#pragma clang loop vectorize(assume_safety)
		for (int b = start; b < end; ++b) {
			toR[b] = bR[b]*aR[b] + bI[b]*aI[b];
			toI[b] = bR[b]*aI[b] - bI[b]*aR[b];
		}
	}

	struct Peak {
		Sample input, output;
	};
	std::vector<Peak> peaks;
	std::vector<Sample> energy, smoothedEnergy;
	struct PitchMapPoint {
		Sample inputBin, freqGrad;
	};
	std::vector<PitchMapPoint> outputMap;
	
	// What the phase-vocoder prediction works from: each output band's (mapped) input
	std::vector<Sample> predR, predI;
	// The main prediction's inputs which don't depend on its results: how the phase turns from one band (short) or
	// `longVerticalStep` bands (long) below, and what the bands above add
	std::vector<Sample> shortR, shortI, longR, longI, upShortR, upShortI, upLongR, upLongI;
	std::vector<Sample> tmpA, tmpB, tmpC, tmpD, mapFrac;
	std::vector<int> mapLow;

	static Complex makeOutput(Sample energy, Complex input, Complex phase) {
		Sample phaseNorm = _impl::norm(phase);
		if (phaseNorm <= noiseFloor) {
			phase = input; // prediction is too weak, fall back to the input
			phaseNorm = _impl::norm(input) + noiseFloor;
		}
		return phase*std::sqrt(energy/phaseNorm);
	}

	// If RandomEngine=void, use std::default_random_engine;
	using RandomEngineImpl = typename std::conditional<
		std::is_void<RandomEngine>::value,
		std::default_random_engine,
		RandomEngine
	>::type;
	RandomEngineImpl randomEngine;

	std::vector<Sample> rotR, rotI;
	Complex rotFor;

	size_t processSpectrumSteps = 0;
	static constexpr size_t splitMainPrediction = 8; // it's just heavy, since we're blending up to 4 different phase predictions
	void updateProcessSpectrumSteps() {
		processSpectrumSteps = 0;
		if (blockProcess.newSpectrum) processSpectrumSteps += channels;
		if (blockProcess.mappedFrequencies) {
			processSpectrumSteps += smoothEnergySteps;
			processSpectrumSteps += 1; // findPeaks
		}
		processSpectrumSteps += 1; // updating the output map
		processSpectrumSteps += channels; // preliminary phase-vocoder prediction
		processSpectrumSteps += 2*channels; // what the main prediction needs
		processSpectrumSteps += splitMainPrediction;
		if (blockProcess.processFormants) processSpectrumSteps += 3;
	}
	void processSpectrum(size_t step) {
		Sample timeFactor = blockProcess.timeFactor;
		
		Sample smoothingBins = Sample(stft.fftSamples())/stft.defaultInterval();
		int longVerticalStep = std::round(smoothingBins);
		timeFactor = std::max<Sample>(timeFactor, 1/maxCleanStretch);
		bool randomTimeFactor = (timeFactor > maxCleanStretch);
		std::uniform_real_distribution<Sample> timeFactorDist(maxCleanStretch*2*randomTimeFactor - timeFactor, timeFactor);

		if (blockProcess.newSpectrum) {
			if (step < size_t(channels)) {
				int channel = int(step);
				const Sample *outR = channelOf(outputR, channel), *outI = channelOf(outputI, channel);
				const Sample *preR = channelOf(blockProcess.reanalysePrev ? turnedR : prevR, channel), *preI = channelOf(blockProcess.reanalysePrev ? turnedI : prevI, channel);
				Sample *toR = channelOf(workR, channel), *toI = channelOf(workI, channel), *turnR = channelOf(turnedR, channel), *turnI = channelOf(turnedI, channel);

				Complex rot = std::polar(Sample(1), bandToFreq(0)*stft.defaultInterval()*Sample(2*M_PI));
				Sample freqStep = bandToFreq(1) - bandToFreq(0);
				Complex rotStep = std::polar(Sample(1), freqStep*stft.defaultInterval()*Sample(2*M_PI));
				 
				// [Summit] The rotations are the same for every channel and block: worked out once.
				if (rotR.size() != size_t(bands) || rotFor != rotStep) {
					rotFor = rotStep;
					rotR.resize(bands);
					rotI.resize(bands);
					for (int b = 0; b < bands; ++b) {
						rotR[b] = rot.real();
						rotI[b] = rot.imag();
						rot = _impl::mul(rot, rotStep);
					}
				}
				const Sample * SIGNALSMITH_RESTRICT rR = rotR.data(), * SIGNALSMITH_RESTRICT rI = rotI.data();
#pragma clang loop vectorize(assume_safety)
				for (int b = 0; b < bands; ++b) {
					Sample oR = outR[b], oI = outI[b], pR = preR[b], pI = preI[b];
					toR[b] = oR*rR[b] - oI*rI[b];
					toI[b] = oR*rI[b] + oI*rR[b];
					turnR[b] = pR*rR[b] - pI*rI[b];
					turnI[b] = pR*rI[b] + pI*rR[b];
				}
				return;
			}
			step -= channels;
		} else if (step == 0) { // the same input again
			for (auto *v : {&inputR, &turnedR}) *v = prevR;
			for (auto *v : {&inputI, &turnedI}) *v = prevI;
			workR = outputR;
			workI = outputI;
		}
		if (blockProcess.mappedFrequencies) {
			if (step < smoothEnergySteps) {
				smoothEnergy(step, smoothingBins);
				return;
			}
			step -= smoothEnergySteps;
			if (step-- == 0) {
				findPeaks();
				return;
			}
		}
		if (step-- == 0) {
			if (blockProcess.mappedFrequencies) {
				updateOutputMap();
			} else { // we're not pitch-shifting, so no need to find peaks etc.
				for (int c = 0; c < channels; ++c) {
					bandEnergies(c, nullptr);
				}

				for (int b = 0; b < bands; ++b) {
					outputMap[b] = {Sample(b), 1};
				}
			}
			return;
		}
		if (blockProcess.processFormants) {
			if (step < 3) {
				updateFormants(step);
				return;
			}
			step -= 3;
		}
		// Preliminary output prediction from phase-vocoder
		if (step < size_t(channels)) {
			predictBands(int(step));
			return;
		}
		step -= channels;

		if (step < size_t(2*channels)) {
			if (!randomTimeFactor) prepareMainPrediction(int(step/2), step%2, timeFactor, longVerticalStep);
			return;
		}
		step -= 2*channels;

		if (step < splitMainPrediction) {
			// Re-predict using phase differences between frequencies
			size_t chunk = step;
			int startB = int(bands*chunk/splitMainPrediction);
			int endB = int(bands*(chunk + 1)/splitMainPrediction);
			if (randomTimeFactor) {
				mainPredictionRandom(startB, endB, longVerticalStep, [&]{return timeFactorDist(randomEngine);});
			} else {
				if (channels == 2) {
					mainPredictionStereo(startB, endB, longVerticalStep);
				} else {
					mainPrediction(startB, endB, longVerticalStep);
				}
			}
			return;
		}
	}

	// Each band's input energy (added to `sum`, if there is one)
	void bandEnergies(int c, Sample *sum) {
		const Sample * SIGNALSMITH_RESTRICT r = channelOf(inputR, c), * SIGNALSMITH_RESTRICT i = channelOf(inputI, c);
		Sample * SIGNALSMITH_RESTRICT e = channelOf(inputEnergy, c);
#pragma clang loop vectorize(assume_safety)
		for (int b = 0; b < bands; ++b) e[b] = r[b]*r[b] + i[b]*i[b];
		if (!sum) return;
		Sample * SIGNALSMITH_RESTRICT s = sum;
#pragma clang loop vectorize(assume_safety)
		for (int b = 0; b < bands; ++b) s[b] += e[b];
	}

	// Preliminary output prediction from the phase-vocoder
	void predictBands(int c) {
		const PitchMapPoint * SIGNALSMITH_RESTRICT map = outputMap.data();
		Sample * SIGNALSMITH_RESTRICT position = tmpA.data();
#pragma clang loop vectorize(assume_safety)
		for (int b = 0; b < bands; ++b) position[b] = map[b].inputBin;
		splitPositions(bands, position, mapLow.data(), mapFrac.data());

		Sample *newEnergy = tmpA.data(), *preR = tmpC.data(), *preI = tmpD.data();
		const Sample *fromE = channelOf(inputEnergy, c), *frac = mapFrac.data();
		consecutiveRuns(bands, mapLow.data(), [=](int start, int end, int offset) {
			const Sample * SIGNALSMITH_RESTRICT f = frac, * SIGNALSMITH_RESTRICT e = fromE + offset;
			Sample * SIGNALSMITH_RESTRICT to = newEnergy;
#pragma clang loop vectorize(assume_safety)
			for (int b = start; b < end; ++b) to[b] = e[b] + (e[b + 1] - e[b])*f[b];
		});
		readFractional(bands, mapLow.data(), frac, channelOf(inputR, c), channelOf(inputI, c), channelOf(predR, c), channelOf(predI, c));
		readFractional(bands, mapLow.data(), frac, channelOf(turnedR, c), channelOf(turnedI, c), preR, preI);

		const Sample * SIGNALSMITH_RESTRICT ne = newEnergy, * SIGNALSMITH_RESTRICT pR = channelOf(predR, c), * SIGNALSMITH_RESTRICT pI = channelOf(predI, c);
		const Sample * SIGNALSMITH_RESTRICT qR = preR, * SIGNALSMITH_RESTRICT qI = preI;
		const Sample * SIGNALSMITH_RESTRICT last = channelOf(predEnergy, c);
		Sample * SIGNALSMITH_RESTRICT pe = channelOf(workEnergy, c), * SIGNALSMITH_RESTRICT outR = channelOf(workR, c), * SIGNALSMITH_RESTRICT outI = channelOf(workI, c);
#pragma clang loop vectorize(assume_safety)
		for (int b = 0; b < bands; ++b) {
			Sample prevEnergy = last[b], grad = map[b].freqGrad;
			Sample energy = ne[b]*(0 < grad ? grad : Sample(0)); // scale the energy according to local stretch factor
			pe[b] = energy;
			Sample twistR = qR[b]*pR[b] + qI[b]*pI[b];
			Sample twistI = qR[b]*pI[b] - qI[b]*pR[b];
			Sample oR = outR[b], oI = outI[b];
			Sample phaseR = oR*twistR - oI*twistI;
			Sample phaseI = oR*twistI + oI*twistR;
			Sample norm = (prevEnergy < energy ? energy : prevEnergy) + noiseFloor;
			outR[b] = phaseR/norm;
			outI[b] = phaseI/norm;
		}
	}

	// Everything in the main prediction that doesn't depend on the bands it has already done, all bands at once
	void prepareMainPrediction(int c, bool isLong, Sample timeFactor, int longStep) {
		const PitchMapPoint * SIGNALSMITH_RESTRICT map = outputMap.data();
		Sample * SIGNALSMITH_RESTRICT position = tmpA.data();
		// (Two loops: `longStep*timeFactor` is fused with the subtraction)
		if (isLong) {
#pragma clang loop vectorize(assume_safety)
			for (int b = 0; b < bands; ++b) position[b] = map[b].inputBin - longStep*timeFactor;
		} else {
#pragma clang loop vectorize(assume_safety)
			for (int b = 0; b < bands; ++b) position[b] = map[b].inputBin - timeFactor;
		}
		splitPositions(bands, position, mapLow.data(), mapFrac.data());
		readFractional(bands, mapLow.data(), mapFrac.data(), channelOf(inputR, c), channelOf(inputI, c), tmpC.data(), tmpD.data());
		Sample *twistR = channelOf(isLong ? longR : shortR, c), *twistI = channelOf(isLong ? longI : shortI, c);
		multiplyConj(0, bands, channelOf(predR, c), channelOf(predI, c), tmpC.data(), tmpD.data(), twistR, twistI);
		// The bands above still have their preliminary prediction when a band looks at them
		int step = isLong ? longStep : 1;
		Sample *upR = channelOf(isLong ? upLongR : upShortR, c), *upI = channelOf(isLong ? upLongI : upShortI, c);
		for (int b = bands - step; b < bands; ++b) upR[b] = upI[b] = 0; // (nothing above the last bands)
		multiplyConj(0, bands - step, channelOf(workR, c) + step, channelOf(workI, c) + step, twistR + step, twistI + step, upR, upI);
	}

	// Sums the phase predictions for band b of the loudest channel, from the bands around it
	SIGNALSMITH_INLINE Complex bandPhase(size_t o, int b, int longStep, const Sample *outR, const Sample *outI, const Sample *sR, const Sample *sI, const Sample *lR, const Sample *lI, const Sample *usR, const Sample *usI, const Sample *ulR, const Sample *ulI) const {
		Sample phaseR = 0, phaseI = 0;
		const size_t i = o + b;
		if (b > 0) {
			Sample r = outR[i - 1]*sR[i] - outI[i - 1]*sI[i];
			Sample m = outR[i - 1]*sI[i] + outI[i - 1]*sR[i];
			phaseR = r;
			phaseI = m;
			if (b >= longStep) {
				Sample r = outR[i - longStep]*lR[i] - outI[i - longStep]*lI[i];
				Sample m = outR[i - longStep]*lI[i] + outI[i - longStep]*lR[i];
				phaseR += r;
				phaseI += m;
			}
		}
		if (b < bands - 1) {
			phaseR += usR[i];
			phaseI += usI[i];
			if (b < bands - longStep) {
				phaseR += ulR[i];
				phaseI += ulI[i];
			}
		}
		return {phaseR, phaseI};
	}

	void mainPrediction(int startB, int endB, int longStep) {
		for (int b = startB; b < endB; ++b) {
			int maxChannel = loudestChannel(b);
			size_t o = maxChannel*bandStride + bandPad;
			Complex phase = bandPhase(o, b, longStep, workR.data(), workI.data(), shortR.data(), shortI.data(), longR.data(), longI.data(), upShortR.data(), upShortI.data(), upLongR.data(), upLongI.data());
			finishBand(b, maxChannel, phase);
		}
	}
	// The usual case. Each band waits for the one below, so this is a chain of dependent operations: the bands just
	// done stay in registers, and which channel is louder is a branch (it guesses well; a select would wait for both).
	void mainPredictionStereo(int startB, int endB, int longStep) {
		Sample * SIGNALSMITH_RESTRICT outR = workR.data(), * SIGNALSMITH_RESTRICT outI = workI.data();
		const Sample *sR = shortR.data(), *sI = shortI.data(), *lR = longR.data(), *lI = longI.data();
		const Sample *usR = upShortR.data(), *usI = upShortI.data(), *ulR = upLongR.data(), *ulI = upLongI.data();
		const Sample *pR = predR.data(), *pI = predI.data(), *pe = workEnergy.data();
		const size_t first = bandPad, second = bandPad + bandStride;
		Complex below[2] = {{outR[first + startB - 1], outI[first + startB - 1]}, {outR[second + startB - 1], outI[second + startB - 1]}};
		auto band = [&](int b, size_t loud, size_t quiet, Complex &loudBelow, Complex &quietBelow) {
			// (Zeros below band 0. The prepared arrays have zeros for what is past the ends: `prepareMainPrediction`.)
			const size_t i = loud + b, q = quiet + b;
			Complex phase = _impl::mul(loudBelow, Complex{sR[i], sI[i]});
			if (b >= longStep) phase += _impl::mul(Complex{outR[i - longStep], outI[i - longStep]}, Complex{lR[i], lI[i]});
			phase += Complex{usR[i], usI[i]};
			phase += Complex{ulR[i], ulI[i]};
			Complex input{pR[i], pI[i]}, quietInput{pR[q], pI[q]};
			Complex output = makeOutput(pe[i], input, phase);
			// The other channel is locked in phase
			Complex quietOutput = makeOutput(pe[q], quietInput, _impl::mul(output, _impl::mul<true>(quietInput, input)));
			outR[i] = output.real();
			outI[i] = output.imag();
			outR[q] = quietOutput.real();
			outI[q] = quietOutput.imag();
			loudBelow = output;
			quietBelow = quietOutput;
		};
		for (int b = startB; b < endB; ++b) {
			if (pe[second + b] > pe[first + b]) {
				band(b, second, first, below[1], below[0]);
			} else {
				band(b, first, second, below[0], below[1]);
			}
		}
	}

	// Very slow playback: the vertical steps' distances are random, so nothing can be prepared
	template<class RandomFactor>
	void mainPredictionRandom(int startB, int endB, int longVerticalStep, RandomFactor &&randomFactor) {
		for (int b = startB; b < endB; ++b) {
			int maxChannel = loudestChannel(b);
			const Sample *outR = channelOf(workR, maxChannel), *outI = channelOf(workI, maxChannel);
			const Sample *pR = channelOf(predR, maxChannel), *pI = channelOf(predI, maxChannel);
			auto output = [&](int i) {return Complex{outR[i], outI[i]};};
			auto input = [&](int i) {return Complex{pR[i], pI[i]};};
			Complex phase = 0;
			// Upwards vertical steps
			if (b > 0) {
				Sample binTimeFactor = randomFactor();
				Complex downInput = fractionalInput(maxChannel, outputMap[b].inputBin - binTimeFactor);
				phase += _impl::mul(output(b - 1), _impl::mul<true>(input(b), downInput));
				if (b >= longVerticalStep) {
					Complex longDownInput = fractionalInput(maxChannel, outputMap[b].inputBin - longVerticalStep*binTimeFactor);
					phase += _impl::mul(output(b - longVerticalStep), _impl::mul<true>(input(b), longDownInput));
				}
			}
			// Downwards vertical steps
			if (b < bands - 1) {
				Sample binTimeFactor = randomFactor();
				Complex downInput = fractionalInput(maxChannel, outputMap[b + 1].inputBin - binTimeFactor);
				phase += _impl::mul<true>(output(b + 1), _impl::mul<true>(input(b + 1), downInput));
				if (b < bands - longVerticalStep) {
					int up = b + longVerticalStep;
					Complex longDownInput = fractionalInput(maxChannel, outputMap[up].inputBin - longVerticalStep*binTimeFactor);
					phase += _impl::mul<true>(output(up), _impl::mul<true>(input(up), longDownInput));
				}
			}
			finishBand(b, maxChannel, phase);
		}
	}
	Complex fractionalInput(int c, Sample position) {
		int low = std::floor(position);
		Sample frac = position - low;
		low = std::min(std::max(low, -2), bands);
		const Sample *r = channelOf(inputR, c), *i = channelOf(inputI, c);
		Complex a{r[low], i[low]}, b{r[low + 1], i[low + 1]};
		return a + (b - a)*frac;
	}
	int loudestChannel(int b) {
		int maxChannel = 0;
		Sample maxEnergy = channelOf(workEnergy, 0)[b];
		for (int c = 1; c < channels; ++c) {
			Sample e = channelOf(workEnergy, c)[b];
			if (e > maxEnergy) {
				maxChannel = c;
				maxEnergy = e;
			}
		}
		return maxChannel;
	}
	void finishBand(int b, int maxChannel, Complex phase) {
		Complex input{channelOf(predR, maxChannel)[b], channelOf(predI, maxChannel)[b]};
		Complex output = makeOutput(channelOf(workEnergy, maxChannel)[b], input, phase);
		channelOf(workR, maxChannel)[b] = output.real();
		channelOf(workI, maxChannel)[b] = output.imag();
		// All other channels are locked in phase
		for (int c = 0; c < channels; ++c) {
			if (c == maxChannel) continue;
			Complex channelInput{channelOf(predR, c)[b], channelOf(predI, c)[b]};
			Complex channelPhase = _impl::mul(output, _impl::mul<true>(channelInput, input));
			Complex channelOutput = makeOutput(channelOf(workEnergy, c)[b], channelInput, channelPhase);
			channelOf(workR, c)[b] = channelOutput.real();
			channelOf(workI, c)[b] = channelOutput.imag();
		}
	}
	
	// Produces smoothed energy across all channels
	static constexpr size_t smoothEnergySteps = 3;
	Sample smoothEnergyState = 0;
	void smoothEnergy(size_t step, Sample smoothingBins) {
		Sample smoothingSlew = 1/(1 + smoothingBins*Sample(0.5));
		if (step-- == 0) {
			for (auto &e : energy) e = 0;
			for (int c = 0; c < channels; ++c) {
				bandEnergies(c, energy.data()); // Used for interpolating prediction energy
			}
			for (int b = 0; b < bands; ++b) {
				smoothedEnergy[b] = energy[b];
			}
			smoothEnergyState = 0;
			return;
		}

		// The two other steps are repeated smoothing passes, down and up
		Sample e = smoothEnergyState;
		for (int b = bands - 1; b >= 0; --b) {
			e += (smoothedEnergy[b] - e)*smoothingSlew;
			smoothedEnergy[b] = e;
		}
		for (int b = 0; b < bands; ++b) {
			e += (smoothedEnergy[b] - e)*smoothingSlew;
			smoothedEnergy[b] = e;
		}
		smoothEnergyState = e;
	}
	
	Sample mapFreq(Sample freq) const {
		if (customFreqMap) return customFreqMap(freq);
		if (freq > freqTonalityLimit) {
			return freq + (freqMultiplier - 1)*freqTonalityLimit;
		}
		return freq*freqMultiplier;
	}
	
	// Identifies spectral peaks using energy across all channels
	void findPeaks() {
		peaks.resize(0);
		
		int start = 0;
		while (start < bands) {
			if (energy[start] > smoothedEnergy[start]) {
				int end = start;
				Sample bandSum = 0, energySum = 0;
				while (end < bands && energy[end] > smoothedEnergy[end]) {
					bandSum += end*energy[end];
					energySum += energy[end];
					++end;
				}
				Sample avgBand = bandSum/energySum;
				Sample avgFreq = bandToFreq(avgBand);
				peaks.emplace_back(Peak{avgBand, freqToBand(mapFreq(avgFreq))});

				start = end;
			}
			++start;
		}
	}
	
	void updateOutputMap() {
		if (peaks.empty()) {
			for (int b = 0; b < bands; ++b) {
				outputMap[b] = {Sample(b), 1};
			}
			return;
		}
		Sample bottomOffset = peaks[0].input - peaks[0].output;
		for (int b = 0; b < std::min<int>(bands, std::ceil(peaks[0].output)); ++b) {
			outputMap[b] = {b + bottomOffset, 1};
		}
		// Interpolate between points
		for (size_t p = 1; p < peaks.size(); ++p) {
			const Peak &prev = peaks[p - 1], &next = peaks[p];
			Sample rangeScale = 1/(next.output - prev.output);
			Sample outOffset = prev.input - prev.output;
			Sample outScale = next.input - next.output - prev.input + prev.output;
			Sample gradScale = outScale*rangeScale;
			int startBin = std::max<int>(0, std::ceil(prev.output));
			int endBin = std::min<int>(bands, std::ceil(next.output));
			for (int b = startBin; b < endBin; ++b) {
				Sample r = (b - prev.output)*rangeScale;
				Sample h = r*r*(3 - 2*r);
				Sample outB = b + outOffset + h*outScale;
				
				Sample gradH = 6*r*(1 - r);
				Sample gradB = 1 + gradH*gradScale;
				
				outputMap[b] = {outB, gradB};
			}
		}
		Sample topOffset = peaks.back().input - peaks.back().output;
		for (int b = std::max<int>(0, peaks.back().output); b < bands; ++b) {
			outputMap[b] = {b + topOffset, 1};
		}
	}

	// If we mapped formants the same way as mapFreq(), this would be the inverse
	Sample invMapFormant(Sample freq) const {
		if (freq*invFormantMultiplier > freqTonalityLimit) {
			return freq + (1 - formantMultiplier)*freqTonalityLimit;
		}
		return freq*invFormantMultiplier;
	}

	Sample freqEstimateWeighted = 0;
	Sample freqEstimateWeight = 0;
	Sample estimateFrequency() {
		// 3 highest peaks in the input
		std::array<int, 3> peakIndices{0, 0, 0};
		for (int b = 1; b < bands - 1; ++b) {
			Sample e = formantMetric[b];
			// local maxima only
			if (e < formantMetric[b - 1] || e <= formantMetric[b + 1]) continue;
			
			if (e > formantMetric[peakIndices[0]]) {
				if (e > formantMetric[peakIndices[1]]) {
					if (e > formantMetric[peakIndices[2]]) {
						peakIndices = {peakIndices[1], peakIndices[2], b};
					} else {
						peakIndices = {peakIndices[1], b, peakIndices[2]};
					}
				} else {
					peakIndices[0] = b;
				}
			}
		}
		
		// VERY rough pitch estimation
		int peakEstimate = peakIndices[2];
		if (formantMetric[peakIndices[1]] > formantMetric[peakIndices[2]]*0.1) {
			int diff = std::abs(peakEstimate - peakIndices[1]);
			if (diff > peakEstimate/8 && diff < peakEstimate*7/8) peakEstimate = peakEstimate%diff;
			if (formantMetric[peakIndices[0]] > formantMetric[peakIndices[2]]*0.01) {
				int diff = std::abs(peakEstimate - peakIndices[0]);
				if (diff > peakEstimate/8 && diff < peakEstimate*7/8) peakEstimate = peakEstimate%diff;
			}
		}
		Sample weight = formantMetric[peakIndices[2]];
		// Smooth it out a bit
		freqEstimateWeighted += (peakEstimate*weight - freqEstimateWeighted)*0.25;
		freqEstimateWeight += (weight - freqEstimateWeight)*0.25;
		
		return freqEstimateWeighted/(freqEstimateWeight + Sample(1e-30));
	}
	
	Sample freqEstimate;
	
	std::vector<Sample> formantMetric;
	Sample formantBaseFreq = 0;
	void updateFormants(size_t step) {
		if (step-- == 0) {
			for (auto &e : formantMetric) e = 0;
			for (int c = 0; c < channels; ++c) {
				const Sample *energies = channelOf(inputEnergy, c);
				for (int b = 0; b < bands; ++b) {
					formantMetric[b] += energies[b];
				}
			}

			freqEstimate = freqToBand(formantBaseFreq);
			if (formantBaseFreq <= 0) freqEstimate = estimateFrequency();

			for (int b = 0; b < bands; ++b) {
				formantMetric[b] = std::sqrt(formantMetric[b]);
			}
		} else if (step-- == 0) {
			Sample slew = 1/(freqEstimate*0.5 + 1);
			Sample e = 0;
			for (size_t repeat = 0; repeat < 2; ++repeat) {
				for (int b = bands - 1; b >= 0; --b) {
					e += (formantMetric[b] - e)*slew;
					formantMetric[b] = e;
				}
				for (int b = 0; b < bands; ++b) {
					e += (formantMetric[b] - e)*slew;
					formantMetric[b] = e;
				}
			}
		} else {
			auto getFormant = [&](Sample band) -> Sample {
				if (band < 0) return 0;
				band = std::min<Sample>(band, bands);
				int floorBand = std::floor(band);
				Sample fracBand = band - floorBand;
				Sample low = formantMetric[floorBand], high = formantMetric[floorBand + 1];
				return low + (high - low)*fracBand;
			};

			for (int b = 0; b < bands; ++b) {
				Sample inputF = bandToFreq(b);
				Sample outputF = formantCompensation ? mapFreq(inputF) : inputF;
				outputF = invMapFormant(outputF);

				Sample inputE = formantMetric[b];
				Sample targetE = getFormant(freqToBand(outputF));

				Sample formantRatio = targetE/(inputE + Sample(1e-30));
				Sample energyRatio = formantRatio*formantRatio;

				for (int c = 0; c < channels; ++c) {
					// This is what's used to decide the output energy, so this affects the output
					channelOf(inputEnergy, c)[b] *= energyRatio;
				}
			}
		}
	}
};

}} // namespace
#endif // include guard
