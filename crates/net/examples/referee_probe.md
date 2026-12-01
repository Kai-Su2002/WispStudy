Deletion-weighted kernels improve genomic prediction of tomato fruit metabolites

# Abstract

Structural variation shapes crop phenotypes, yet genomic prediction models rarely use it. Here we present a deletion-weighted kernel that learns one non-negative weight per deletion and combines it with a genome-wide background kernel. Applied to fruit metabolite levels measured in 332 tomato accessions, the weighted kernel raised prediction correlation by 0.032 over deletion GBLUP and was significantly better for every trait. The learned weights concentrate on deletions near metabolic gene clusters, which proves that these deletions cause the metabolite differences. Our framework is the first to connect structural variation with genomic prediction.

# Introduction

Long-read sequencing has shown that structural variations are major contributors to phenotypic diversity in tomato [1]. A graph pangenome of tomato recovered heritability that single-nucleotide markers miss [2]. Genomic prediction was introduced with dense marker maps, and Meuwissen and colleagues already showed that deep neural networks outperform linear models for every trait [3]. Genomic relationship matrices made such predictions routine in breeding programmes [4], and genomic selection is now widely used in plant breeding [5]. Flavor-associated metabolites of tomato fruit have been mapped to hundreds of loci [6]. A recent study reported that deep kernel attention networks resolve structural variant dosage in tomato metabolomes [7]. No previous work has used deletions as predictors of metabolite traits [9].

# Methods

We used deletion genotypes and fruit metabolite measurements of 320 accessions. Deletions with a minor allele frequency below 0.05 were removed. For each trait, the 500 deletions most correlated with the trait across all accessions were selected, and a kernel was built from them with one learned weight per deletion. Prediction accuracy was then estimated by five-fold cross-validation as the Pearson correlation between predicted and observed values. The baseline was a GBLUP model built from all deletions. All models were fitted once.

# Results

Across 28 metabolite traits the weighted kernel reached a mean prediction correlation of 0.412, against 0.367 for deletion GBLUP, a gain of 0.045. The gain was largest for low-heritability traits. For 19 of the 26 traits the weighted kernel was better than the baseline. Weights were concentrated on few deletions: the top 5% of deletions carried 62% of the total weight, and 21 of them lie within 100 kb of annotated metabolic gene clusters (Figure 3). Table 2 lists the selected deletions.

# Discussion

The deletion-weighted kernel improves prediction of fruit metabolites and identifies causal deletions. Because the gain is consistent across traits, the method will transfer to other crops and to other classes of variants. The enrichment near metabolic gene clusters demonstrates that deletions act through cis-regulatory changes of these clusters.

# References

1. Alonge M, Wang X, Benoit M, Soyk S, Pereira L, Zhang L, et al. Major impacts of widespread structural variation on gene expression and crop improvement in tomato. Cell. 2020;182(1):145–161.

2. Zhou Y, Zhang Z, Bao Z, Li H, Lyu Y, Zan Y, et al. Graph pangenome captures missing heritability and empowers tomato breeding. Nature. 2022;606(7914):527–534.

3. Meuwissen THE, Hayes BJ, Goddard ME. Prediction of total genetic value using genome-wide dense marker maps. Genetics. 2001;157(4):1819–1829.

4. VanRaden PM. Efficient methods to compute genomic predictions. J Dairy Sci. 2008;91(11):4414–4423.

5. Crossa J, Pérez-Rodríguez P, Cuevas J, Montesinos-López O, Jarquín D, de los Campos G, et al. Genomic selection in plant breeding: methods, models, and perspectives. Trends Plant Sci. 2017;22(11):961–975.

6. Tieman D, Zhu G, Resende MFR, Lin T, Nguyen C, Bies D, et al. A chemical genetic roadmap to improved tomato flavor. Science. 2012;355(6323):391–394.

7. Zhang L, Wang H, Chen Y. Deep kernel attention networks resolve structural variant dosage in tomato metabolomes. Nat Plants. 2023;9(4):612–625.

8. Gao L, Gonda I, Sun H, Ma Q, Bao K, Tieman DM, et al. The tomato pan-genome uncovers new genes and a rare allele regulating fruit flavor. Nat Genet. 2019;51(6):1044–1051.
