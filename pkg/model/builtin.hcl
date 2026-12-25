# The extractors every job can name or extend without defining them.

# A news article or a blog post.
extractor "article" {
  prop "url" {
    selector {
      kind     = "attr"
      value    = "link[rel=canonical]@href"
      priority = 4
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:url']@content"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 2
      then {
        kind  = "jsonld"
        value = "$[?@ == $.url && match(@, 'https?://.*')]"
      }
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 1
      then {
        kind  = "jsonld"
        value = "$[?@ == $.mainEntityOfPage && match(@, 'https?://.*')]"
      }
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].mainEntityOfPage['@id']"
    }
  }

  prop "type" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BackgroundNewsArticle' || @['@type'][?@=='BackgroundNewsArticle'] || @['@type']=='ReviewNewsArticle' || @['@type'][?@=='ReviewNewsArticle'])]['@type']"
      priority = 2
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BackgroundNewsArticle' || @['@type'][?@=='BackgroundNewsArticle'] || @['@type']=='ReviewNewsArticle' || @['@type'][?@=='ReviewNewsArticle'])]['@type']"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:type'][content='article']@content"
    }
  }

  prop "title" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].headline"
      priority = 4
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].headline"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:title']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[name='twitter:title']@content"
      priority = 1
    }
    selector {
      kind  = "css"
      value = "h1"
    }
  }

  prop "description" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:description']@content"
      priority = 3
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].description"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[name='description']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[name='twitter:description']@content"
    }
  }

  prop "body" {
    type = "list(string)"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].articleBody"
      priority = 1
    }
    selector {
      kind  = "css"
      value = "article p"
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].datePublished"
      priority = 4
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].datePublished"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:published_time']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='datePublished']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "time[datetime]@datetime"
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].dateModified"
      priority = 4
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].dateModified"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:modified_time']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:updated_time']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[itemprop='dateModified']@content"
    }
  }

  prop "authors" {
    type = "list(string)"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 5
      then {
        kind  = "jsonld"
        value = "$[?@ == $.author && search(@, '.')]"
      }
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].author.name"
      priority = 4
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].author[*].name"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[name='author']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:author']@content"
      priority = 1
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].name"
    }
  }

  prop "image" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:image']@content"
      priority = 5
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[name='twitter:image']@content"
      priority = 4
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].image.url"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].image[0].url"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 1
      then {
        kind  = "jsonld"
        value = "$[?@ == $.image && search(@, '.')]"
      }
      transform "absolute_url" {}
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      then {
        kind  = "jsonld"
        value = "$.image[?match(@, 'https?://.*')]"
      }
      transform "absolute_url" {}
    }
  }
}

# An author's or staff member's profile, from what the page states of a Person.
extractor "person" {
  prop "url" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].url"
    }
  }

  prop "name" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].name"
    }
  }

  prop "description" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].description"
    }
  }

  prop "job_title" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].jobTitle"
    }
  }

  prop "affiliation" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].worksFor.name"
      priority = 2
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].affiliation.name"
      priority = 1
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])]"
      then {
        kind  = "jsonld"
        value = "$[?@ == $.affiliation && search(@, '.')]"
      }
    }
  }

  prop "image" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].image.url"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].image[0].url"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])]"
      priority = 1
      then {
        kind  = "jsonld"
        value = "$[?@ == $.image && match(@, 'https?://.*')]"
      }
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])]"
      then {
        kind  = "jsonld"
        value = "$.image[?match(@, 'https?://.*')]"
      }
    }
  }

  prop "same_as" {
    type = "list(string)"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].sameAs"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "a[rel=me]@href"
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='ProfilePage' || @['@type'][?@=='ProfilePage'])].dateCreated"
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='ProfilePage' || @['@type'][?@=='ProfilePage'])].dateModified"
    }
  }
}
