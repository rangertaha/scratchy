# The kinds of item there are at first. They are kept in the database, where
# they can be changed and others added.

type "article" {
  description = "A news story, report, blog post or opinion piece with a headline, written by someone and published on a date."
  prop "title" {
    unique = true
    required = true
  }
  prop "body" {
    type = "list(string)"
    long = true
  }
  prop "description" {
    long = true
  }
  prop "authors" {
    type = "list(string)"
  }
  prop "published" {
    type = "date"
  }
  prop "modified" {
    type = "date"
  }
  prop "image" {}
  prop "topics" {
    type = "list(string)"
  }
  prop "section" {}
  prop "language" {}
  prop "url" {
    unique = true
    title = "URL"
  }
}

type "profile" {
  description = "A person: a journalist, author, reporter or member of staff, with a biography, a job and links to their social accounts."
  prop "name" {
    required = true
  }
  prop "description" {
    long = true
  }
  prop "job_title" {}
  prop "affiliation" {}
  prop "image" {}
  prop "same_as" {
    type = "list(string)"
  }
  prop "stories" {
    type = "list(object)"
  }
  prop "url" {
    title = "URL"
  }
}

type "asset" {
  description = "Something that is traded: a company's shares, a metal, fund, coin or commodity, with its ticker symbol and market value."
  prop "symbol" {
    unique = true
    required = true
  }
  prop "name" {
    unique = true
    required = true
  }
  prop "price" {
    type = "number"
  }
  prop "currency" {}
  prop "market_cap" {
    type = "number"
  }
  prop "change_1d" {
    title = "Change in a day, %"
    type  = "number"
  }
  prop "change_1y" {
    title = "Change in a year, %"
    type  = "number"
  }
  prop "class" {}
  prop "rank" {
    type = "number"
  }
  prop "country" {}
  prop "sectors" {
    type = "list(string)"
  }
  prop "description" {
    long = true
  }
  prop "url" {
    title = "URL"
  }
}

type "price" {
  description = "What an asset, currency pair or bond was worth at a time: a quote, rate or closing price."
  prop "symbol" {
    unique = true
    required = true
  }
  prop "price" {
    type     = "number"
    required = true
  }
  prop "date" {
    unique = true
    type     = "date"
    required = true
  }
  prop "currency" {}
  prop "open" {
    type = "number"
  }
  prop "high" {
    type = "number"
  }
  prop "low" {
    type = "number"
  }
  prop "volume" {
    type = "number"
  }
}

type "organization" {
  description = "A company, agency, club or other group, with its address, people and accounts."
  standard = "schema:Organization"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "legal_name" {
    keys = ["legalName"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "logo" {
    keys = ["logo", "microformats:h-card.u-logo"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
  prop "telephone" {
    keys = ["telephone", "microformats:h-card.p-tel"]
  }
  prop "email" {
    keys = ["email", "microformats:h-card.u-email"]
  }
  prop "address" {
    keys = ["address.streetAddress", "microformats:h-card.p-street-address"]
  }
  prop "city" {
    keys = ["address.addressLocality", "microformats:h-card.p-locality"]
  }
  prop "country" {
    keys = ["address.addressCountry", "microformats:h-card.p-country-name"]
  }
  prop "founded" {
    type = "date"
    keys = ["foundingDate"]
  }
  prop "founders" {
    type = "list(string)"
    keys = ["founder.name"]
  }
  prop "employees" {
    type = "number"
    keys = ["numberOfEmployees.value"]
  }
  prop "industry" {
    keys = ["industry"]
  }
  prop "same_as" {
    type = "list(string)"
    keys = ["sameAs"]
  }
}

type "place" {
  description = "A location: a town, building, shop, park or restaurant, with its address and position."
  standard = "schema:Place"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "address" {
    keys = ["address.streetAddress", "microformats:h-adr.p-street-address"]
  }
  prop "city" {
    keys = ["address.addressLocality", "microformats:h-adr.p-locality"]
  }
  prop "region" {
    keys = ["address.addressRegion", "microformats:h-adr.p-region"]
  }
  prop "postal_code" {
    keys = ["address.postalCode", "microformats:h-adr.p-postal-code"]
  }
  prop "country" {
    keys = ["address.addressCountry", "microformats:h-adr.p-country-name"]
  }
  prop "latitude" {
    type = "number"
    keys = ["geo.latitude", "place:location:latitude", "microformats:h-adr.p-latitude"]
  }
  prop "longitude" {
    type = "number"
    keys = ["geo.longitude", "place:location:longitude", "microformats:h-adr.p-longitude"]
  }
  prop "telephone" {
    keys = ["telephone"]
  }
  prop "opening_hours" {
    type = "list(string)"
    keys = ["openingHours"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "product" {
  description = "Something for sale, with its brand, price, stock and rating."
  standard = "schema:Product"
  declared = true
  prop "name" {
    unique = true
    keys = ["name", "microformats:h-product.p-name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "brand" {
    keys = ["brand", "product:brand", "microformats:h-product.p-brand"]
  }
  prop "description" {
    keys = ["description", "microformats:h-product.e-description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "sku" {
    unique = true
    keys = ["sku", "product:retailer_item_id"]
  }
  prop "gtin" {
    keys = ["gtin"]
  }
  prop "mpn" {
    keys = ["mpn"]
  }
  prop "price" {
    type = "number"
    keys = ["offers.price", "product:price:amount", "microformats:h-product.p-price"]
    required = true
  }
  prop "currency" {
    keys = ["offers.priceCurrency", "product:price:currency"]
  }
  prop "availability" {
    keys = ["offers.availability", "product:availability"]
  }
  prop "condition" {
    keys = ["offers.itemCondition", "product:condition"]
  }
  prop "seller" {
    keys = ["offers.seller.name"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "reviews" {
    type = "number"
    keys = ["aggregateRating.reviewCount"]
  }
  prop "category" {
    keys = ["category", "product:category", "microformats:h-product.p-category"]
  }
  prop "color" {
    keys = ["color"]
  }
  prop "size" {
    keys = ["size"]
  }
  prop "image" {
    keys = ["image", "microformats:h-product.u-photo", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "microformats:h-product.u-url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "review" {
  description = "What someone thinks of a product, place, film or service, mostly with a rating."
  standard = "schema:Review"
  declared = true
  prop "item" {
    keys = ["itemReviewed.name", "microformats:h-review.p-item"]
    required = true
  }
  prop "author" {
    keys = ["author.name", "microformats:h-review.p-author", "article:author", "html:author", "DC.creator"]
  }
  prop "rating" {
    type = "number"
    keys = ["reviewRating.ratingValue", "microformats:h-review.p-rating"]
  }
  prop "best_rating" {
    type = "number"
    keys = ["reviewRating.bestRating", "microformats:h-review.p-best"]
  }
  prop "title" {
    keys = ["name", "microformats:h-review.p-name", "og:title", "twitter:title", "DC.title"]
  }
  prop "body" {
    keys = ["reviewBody", "microformats:h-review.e-content"]
    long = true
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "microformats:h-review.dt-published", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "event" {
  description = "Something that takes place at a time: a concert, match, conference or meeting."
  standard = "schema:Event"
  declared = true
  prop "name" {
    unique = true
    keys = ["name", "microformats:h-event.p-name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "start" {
    unique = true
    type = "date"
    keys = ["startDate", "microformats:h-event.dt-start"]
    required = true
  }
  prop "end" {
    type = "date"
    keys = ["endDate", "microformats:h-event.dt-end"]
  }
  prop "description" {
    keys = ["description", "microformats:h-event.p-summary", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "location" {
    keys = ["location.name", "microformats:h-event.p-location"]
  }
  prop "address" {
    keys = ["location.address.streetAddress"]
  }
  prop "city" {
    keys = ["location.address.addressLocality"]
  }
  prop "country" {
    keys = ["location.address.addressCountry"]
  }
  prop "organizer" {
    keys = ["organizer.name", "microformats:h-event.p-organizer"]
  }
  prop "performers" {
    type = "list(string)"
    keys = ["performer.name"]
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "status" {
    keys = ["eventStatus"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "microformats:h-event.u-url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "job_posting" {
  description = "A vacancy, with the employer, place and pay."
  standard = "schema:JobPosting"
  declared = true
  prop "title" {
    unique = true
    keys = ["title"]
    required = true
  }
  prop "employer" {
    keys = ["hiringOrganization.name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "location" {
    keys = ["jobLocation.address.addressLocality"]
  }
  prop "country" {
    keys = ["jobLocation.address.addressCountry"]
  }
  prop "remote" {
    keys = ["jobLocationType"]
  }
  prop "employment" {
    type = "list(string)"
    keys = ["employmentType"]
  }
  prop "salary_min" {
    type = "number"
    keys = ["baseSalary.minValue"]
  }
  prop "salary_max" {
    type = "number"
    keys = ["baseSalary.maxValue"]
  }
  prop "salary" {
    type = "number"
    keys = ["baseSalary.value.value"]
  }
  prop "currency" {
    keys = ["baseSalary.currency"]
  }
  prop "salary_unit" {
    keys = ["baseSalary.unitText"]
  }
  prop "skills" {
    type = "list(string)"
    keys = ["skills"]
  }
  prop "published" {
    type = "date"
    keys = ["datePosted"]
  }
  prop "expires" {
    type = "date"
    keys = ["validThrough"]
  }
  prop "url" {
    unique = true
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "recipe" {
  description = "How to make a dish or drink, with its ingredients and steps."
  standard = "schema:Recipe"
  declared = true
  prop "name" {
    keys = ["name", "microformats:h-recipe.p-name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "author" {
    keys = ["author.name", "microformats:h-recipe.p-author", "article:author", "html:author", "DC.creator"]
  }
  prop "ingredients" {
    type = "list(string)"
    keys = ["recipeIngredient", "microformats:h-recipe.p-ingredient"]
    required = true
  }
  prop "steps" {
    type = "list(string)"
    keys = ["recipeInstructions.text", "microformats:h-recipe.e-instructions"]
  }
  prop "yield" {
    keys = ["recipeYield", "microformats:h-recipe.p-yield"]
  }
  prop "prep_time" {
    keys = ["prepTime"]
  }
  prop "cook_time" {
    keys = ["cookTime"]
  }
  prop "total_time" {
    keys = ["totalTime", "microformats:h-recipe.dt-duration"]
  }
  prop "category" {
    keys = ["recipeCategory"]
  }
  prop "cuisine" {
    keys = ["recipeCuisine"]
  }
  prop "calories" {
    keys = ["nutrition.calories"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "microformats:h-recipe.dt-published", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "image" {
    keys = ["image", "microformats:h-recipe.u-photo", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "how_to" {
  description = "Instructions, step by step."
  standard = "schema:HowTo"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "steps" {
    type = "list(string)"
    keys = ["step.text"]
  }
  prop "tools" {
    type = "list(string)"
    keys = ["tool.name"]
  }
  prop "supplies" {
    type = "list(string)"
    keys = ["supply.name"]
  }
  prop "total_time" {
    keys = ["totalTime"]
  }
  prop "cost" {
    keys = ["estimatedCost.value"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "question" {
  description = "A question with its answers, as in a forum or a list of frequent questions."
  standard = "schema:Question"
  declared = true
  prop "title" {
    keys = ["name"]
    required = true
  }
  prop "body" {
    keys = ["text"]
    long = true
  }
  prop "author" {
    keys = ["author.name", "article:author", "html:author", "DC.creator"]
  }
  prop "answer" {
    keys = ["acceptedAnswer.text"]
    long = true
  }
  prop "answers" {
    type = "list(string)"
    keys = ["suggestedAnswer.text"]
  }
  prop "answer_count" {
    type = "number"
    keys = ["answerCount"]
  }
  prop "votes" {
    type = "number"
    keys = ["upvoteCount"]
  }
  prop "published" {
    type = "date"
    keys = ["dateCreated"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "discussion" {
  description = "A post in a forum or on a social network, with its replies."
  standard = "schema:DiscussionForumPosting"
  declared = true
  prop "title" {
    keys = ["headline", "microformats:h-entry.p-name", "og:title", "twitter:title", "DC.title"]
  }
  prop "body" {
    keys = ["text", "microformats:h-entry.e-content"]
    required = true
    long = true
  }
  prop "author" {
    keys = ["author.name", "microformats:h-entry.p-author", "article:author", "html:author", "DC.creator"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "microformats:h-entry.dt-published", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "replies" {
    type = "number"
    keys = ["commentCount"]
  }
  prop "comments" {
    type = "list(string)"
    keys = ["comment.text"]
  }
  prop "likes" {
    type = "number"
    keys = ["interactionStatistic.userInteractionCount"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "microformats:h-entry.u-url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "comment" {
  description = "What a reader wrote under an article, video or post."
  standard = "schema:Comment"
  declared = true
  prop "body" {
    keys = ["text"]
    required = true
    long = true
  }
  prop "author" {
    keys = ["author.name"]
  }
  prop "published" {
    type = "date"
    keys = ["dateCreated", "datePublished"]
  }
  prop "votes" {
    type = "number"
    keys = ["upvoteCount"]
  }
  prop "parent" {
    keys = ["parentItem.url"]
  }
  prop "url" {
    unique = true
    title = "URL"
    keys = ["url"]
  }
}

type "video" {
  description = "A film clip, broadcast or other video."
  standard = "schema:VideoObject"
  declared = true
  prop "title" {
    unique = true
    keys = ["name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "channel" {
    keys = ["author.name", "article:author", "html:author", "DC.creator"]
  }
  prop "duration" {
    keys = ["duration", "video:duration"]
  }
  prop "published" {
    type = "date"
    keys = ["uploadDate", "video:release_date"]
  }
  prop "views" {
    type = "number"
    keys = ["interactionStatistic.userInteractionCount"]
  }
  prop "thumbnail" {
    keys = ["thumbnailUrl"]
  }
  prop "video" {
    keys = ["contentUrl", "og:video"]
  }
  prop "embed" {
    keys = ["embedUrl", "twitter:player"]
  }
  prop "transcript" {
    keys = ["transcript"]
    long = true
  }
  prop "url" {
    unique = true
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "image" {
  description = "A photo, drawing or chart, with who made it and what is on it."
  standard = "schema:ImageObject"
  declared = true
  prop "image" {
    keys = ["contentUrl"]
    required = true
  }
  prop "title" {
    keys = ["name"]
  }
  prop "caption" {
    keys = ["caption"]
    long = true
  }
  prop "creator" {
    keys = ["creator.name"]
  }
  prop "credit" {
    keys = ["creditText"]
  }
  prop "license" {
    keys = ["license"]
  }
  prop "copyright" {
    keys = ["copyrightNotice"]
  }
  prop "width" {
    type = "number"
    keys = ["width"]
  }
  prop "height" {
    type = "number"
    keys = ["height"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished"]
  }
}

type "podcast_episode" {
  description = "An episode of a podcast."
  standard = "schema:PodcastEpisode"
  declared = true
  prop "title" {
    keys = ["name"]
    required = true
  }
  prop "podcast" {
    keys = ["partOfSeries.name"]
  }
  prop "number" {
    type = "number"
    keys = ["episodeNumber"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "audio" {
    keys = ["associatedMedia.contentUrl", "og:audio"]
  }
  prop "duration" {
    keys = ["duration"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "song" {
  description = "A recording of a song or piece of music."
  standard = "schema:MusicRecording"
  declared = true
  prop "title" {
    keys = ["name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "artist" {
    keys = ["byArtist.name", "music:musician"]
    required = true
  }
  prop "album" {
    keys = ["inAlbum.name", "music:album"]
  }
  prop "duration" {
    keys = ["duration", "music:duration"]
  }
  prop "isrc" {
    keys = ["isrcCode"]
  }
  prop "genre" {
    keys = ["genre"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "album" {
  description = "A collection of songs that came out together."
  standard = "schema:MusicAlbum"
  declared = true
  prop "title" {
    keys = ["name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "artist" {
    keys = ["byArtist.name", "music:musician"]
    required = true
  }
  prop "tracks" {
    type = "list(string)"
    keys = ["track.name"]
  }
  prop "genre" {
    keys = ["genre"]
  }
  prop "label" {
    keys = ["albumRelease.recordLabel.name"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "music:release_date", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "book" {
  description = "A book or e-book."
  standard = "schema:Book"
  declared = true
  prop "title" {
    unique = true
    keys = ["name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "authors" {
    type = "list(string)"
    keys = ["author.name", "book:author"]
    required = true
  }
  prop "isbn" {
    unique = true
    keys = ["isbn", "book:isbn", "citation_isbn"]
  }
  prop "publisher" {
    keys = ["publisher.name", "DC.publisher", "og:site_name"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "book:release_date", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "language" {
    keys = ["inLanguage", "og:locale", "DC.language"]
  }
  prop "pages" {
    type = "number"
    keys = ["numberOfPages"]
  }
  prop "format" {
    keys = ["bookFormat"]
  }
  prop "genre" {
    keys = ["genre"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "movie" {
  description = "A film."
  standard = "schema:Movie"
  declared = true
  prop "title" {
    keys = ["name"]
    required = true
  }
  prop "directors" {
    type = "list(string)"
    keys = ["director.name", "video:director"]
  }
  prop "actors" {
    type = "list(string)"
    keys = ["actor.name", "video:actor"]
  }
  prop "writers" {
    type = "list(string)"
    keys = ["author.name", "video:writer", "article:author", "html:author", "DC.creator"]
  }
  prop "genre" {
    type = "list(string)"
    keys = ["genre"]
  }
  prop "duration" {
    keys = ["duration", "video:duration"]
  }
  prop "released" {
    type = "date"
    keys = ["datePublished", "video:release_date", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "certificate" {
    keys = ["contentRating"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "tv_series" {
  description = "A television series."
  standard = "schema:TVSeries"
  declared = true
  prop "title" {
    keys = ["name"]
    required = true
  }
  prop "creators" {
    type = "list(string)"
    keys = ["creator.name"]
  }
  prop "actors" {
    type = "list(string)"
    keys = ["actor.name", "video:actor"]
  }
  prop "seasons" {
    type = "number"
    keys = ["numberOfSeasons"]
  }
  prop "episodes" {
    type = "number"
    keys = ["numberOfEpisodes"]
  }
  prop "genre" {
    type = "list(string)"
    keys = ["genre"]
  }
  prop "started" {
    type = "date"
    keys = ["startDate"]
  }
  prop "ended" {
    type = "date"
    keys = ["endDate"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "software" {
  description = "A program, app or library."
  standard = "schema:SoftwareApplication"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "version" {
    keys = ["softwareVersion"]
  }
  prop "author" {
    keys = ["author.name", "article:author", "html:author", "DC.creator"]
  }
  prop "category" {
    keys = ["applicationCategory"]
  }
  prop "systems" {
    keys = ["operatingSystem"]
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "downloads" {
    type = "number"
    keys = ["interactionStatistic.userInteractionCount"]
  }
  prop "license" {
    keys = ["license", "DCTERMS.license", "DC.rights"]
  }
  prop "requirements" {
    keys = ["softwareRequirements"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "repository" {
  description = "A project with source code."
  standard = "schema:SoftwareSourceCode"
  declared = true
  prop "name" {
    unique = true
    keys = ["name"]
    required = true
  }
  prop "owner" {
    keys = ["author.name", "article:author", "html:author", "DC.creator"]
  }
  prop "language" {
    keys = ["programmingLanguage.name"]
  }
  prop "license" {
    keys = ["license", "DCTERMS.license", "DC.rights"]
  }
  prop "repository" {
    keys = ["codeRepository"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "topics" {
    type = "list(string)"
    keys = ["keywords", "article:tag", "html:keywords", "DC.subject"]
  }
  prop "stars" {
    type = "number"
  }
  prop "forks" {
    type = "number"
  }
  prop "created" {
    type = "date"
    keys = ["dateCreated"]
  }
  prop "updated" {
    type = "date"
    keys = ["dateModified", "article:modified_time", "DCTERMS.modified"]
  }
  prop "url" {
    unique = true
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "dataset" {
  description = "Data to download, with who made it and under which terms."
  standard = "schema:Dataset"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "creator" {
    keys = ["creator.name"]
  }
  prop "publisher" {
    keys = ["publisher.name", "DC.publisher", "og:site_name"]
  }
  prop "license" {
    keys = ["license", "DCTERMS.license", "DC.rights"]
  }
  prop "formats" {
    type = "list(string)"
    keys = ["distribution.encodingFormat"]
  }
  prop "downloads" {
    type = "list(string)"
    keys = ["distribution.contentUrl"]
  }
  prop "period" {
    keys = ["temporalCoverage"]
  }
  prop "area" {
    keys = ["spatialCoverage.name"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "modified" {
    type = "date"
    keys = ["dateModified", "article:modified_time", "DCTERMS.modified"]
  }
  prop "doi" {
    keys = ["identifier"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "course" {
  description = "A course or class."
  standard = "schema:Course"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "provider" {
    keys = ["provider.name"]
  }
  prop "instructor" {
    keys = ["hasCourseInstance.instructor.name"]
  }
  prop "level" {
    keys = ["educationalLevel"]
  }
  prop "mode" {
    keys = ["hasCourseInstance.courseMode"]
  }
  prop "start" {
    type = "date"
    keys = ["hasCourseInstance.startDate"]
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "paper" {
  description = "A scientific paper, preprint or thesis."
  standard = "scholar:journal_article"
  declared = true
  prop "title" {
    unique = true
    keys = ["citation_title", "schema:ScholarlyArticle.name", "schema:ScholarlyArticle.headline", "DC.title"]
    required = true
  }
  prop "authors" {
    type = "list(string)"
    keys = ["citation_author", "schema:ScholarlyArticle.author.name", "DC.creator"]
  }
  prop "abstract" {
    keys = ["citation_abstract", "schema:ScholarlyArticle.abstract", "DCTERMS.abstract", "DC.description"]
    long = true
  }
  prop "journal" {
    keys = ["citation_journal_title", "schema:ScholarlyArticle.isPartOf.name"]
  }
  prop "volume" {
    keys = ["citation_volume"]
  }
  prop "issue" {
    keys = ["citation_issue"]
  }
  prop "first_page" {
    keys = ["citation_firstpage"]
  }
  prop "last_page" {
    keys = ["citation_lastpage"]
  }
  prop "doi" {
    unique = true
    keys = ["citation_doi", "DC.identifier"]
  }
  prop "published" {
    type = "date"
    keys = ["citation_publication_date", "citation_online_date", "schema:ScholarlyArticle.datePublished", "DC.date"]
  }
  prop "keywords" {
    type = "list(string)"
    keys = ["citation_keywords", "schema:ScholarlyArticle.keywords", "DC.subject"]
  }
  prop "publisher" {
    keys = ["citation_publisher", "schema:ScholarlyArticle.publisher.name", "DC.publisher"]
  }
  prop "pdf" {
    keys = ["citation_pdf_url"]
  }
}

type "report" {
  description = "A report, filing, white paper or other official document."
  standard = "schema:Report"
  declared = true
  prop "title" {
    keys = ["name"]
    required = true
  }
  prop "number" {
    keys = ["reportNumber", "citation_technical_report_number"]
  }
  prop "author" {
    keys = ["author.name", "article:author", "html:author", "DC.creator"]
  }
  prop "publisher" {
    keys = ["publisher.name", "citation_technical_report_institution", "DC.publisher", "og:site_name"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "file" {
    keys = ["encoding.contentUrl"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "law" {
  description = "A law, regulation or decision."
  standard = "schema:Legislation"
  declared = true
  prop "title" {
    keys = ["name"]
    required = true
  }
  prop "number" {
    keys = ["legislationIdentifier"]
  }
  prop "type" {
    keys = ["legislationType"]
  }
  prop "jurisdiction" {
    keys = ["legislationJurisdiction.name"]
  }
  prop "date" {
    type = "date"
    keys = ["legislationDate"]
  }
  prop "in_force" {
    keys = ["legislationLegalForce"]
  }
  prop "changes" {
    type = "list(string)"
    keys = ["legislationChanges.name"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "statement" {
  description = "A claim that someone checked, with the verdict."
  standard = "schema:ClaimReview"
  declared = true
  prop "claim" {
    keys = ["claimReviewed"]
    required = true
  }
  prop "verdict" {
    keys = ["reviewRating.alternateName"]
    required = true
  }
  prop "speaker" {
    keys = ["itemReviewed.author.name"]
  }
  prop "rating" {
    type = "number"
    keys = ["reviewRating.ratingValue"]
  }
  prop "reviewer" {
    keys = ["author.name", "article:author", "html:author", "DC.creator"]
  }
  prop "published" {
    type = "date"
    keys = ["datePublished", "article:published_time", "DCTERMS.issued", "DC.date"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "property" {
  description = "A home, office or piece of land for sale or to let."
  standard = "schema:Accommodation"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "rooms" {
    type = "number"
    keys = ["numberOfRooms"]
  }
  prop "bedrooms" {
    type = "number"
    keys = ["numberOfBedrooms"]
  }
  prop "bathrooms" {
    type = "number"
    keys = ["numberOfBathroomsTotal"]
  }
  prop "area" {
    type = "number"
    keys = ["floorSize.value"]
  }
  prop "area_unit" {
    keys = ["floorSize.unitText"]
  }
  prop "address" {
    keys = ["address.streetAddress"]
  }
  prop "city" {
    keys = ["address.addressLocality"]
  }
  prop "country" {
    keys = ["address.addressCountry"]
  }
  prop "latitude" {
    type = "number"
    keys = ["geo.latitude"]
  }
  prop "longitude" {
    type = "number"
    keys = ["geo.longitude"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "vehicle" {
  description = "A car, motorcycle, boat or other vehicle, mostly for sale."
  standard = "schema:Vehicle"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "brand" {
    keys = ["brand.name"]
  }
  prop "model" {
    keys = ["model"]
  }
  prop "year" {
    keys = ["vehicleModelDate"]
  }
  prop "mileage" {
    type = "number"
    keys = ["mileageFromOdometer.value"]
  }
  prop "fuel" {
    keys = ["fuelType"]
  }
  prop "gearbox" {
    keys = ["vehicleTransmission"]
  }
  prop "color" {
    keys = ["color"]
  }
  prop "vin" {
    keys = ["vehicleIdentificationNumber"]
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "seller" {
    keys = ["offers.seller.name"]
  }
  prop "image" {
    keys = ["image", "og:image", "twitter:image"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "match" {
  description = "A match or race, with who played and the result."
  standard = "schema:SportsEvent"
  declared = true
  prop "name" {
    unique = true
    keys = ["name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "start" {
    unique = true
    type = "date"
    keys = ["startDate"]
    required = true
  }
  prop "home" {
    keys = ["homeTeam.name"]
  }
  prop "away" {
    keys = ["awayTeam.name"]
  }
  prop "home_score" {
    type = "number"
  }
  prop "away_score" {
    type = "number"
  }
  prop "competition" {
    keys = ["superEvent.name"]
  }
  prop "sport" {
    keys = ["sport"]
  }
  prop "venue" {
    keys = ["location.name"]
  }
  prop "status" {
    keys = ["eventStatus"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "service" {
  description = "Something that is done for customers, with who offers it."
  standard = "schema:Service"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "provider" {
    keys = ["provider.name"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "type" {
    keys = ["serviceType"]
  }
  prop "area" {
    keys = ["areaServed.name"]
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "rating" {
    type = "number"
    keys = ["aggregateRating.ratingValue"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "trip" {
  description = "A flight, train ride, cruise or tour."
  standard = "schema:Trip"
  declared = true
  prop "name" {
    keys = ["name"]
    required = true
  }
  prop "provider" {
    keys = ["provider.name"]
  }
  prop "departs" {
    type = "date"
    keys = ["departureTime"]
  }
  prop "arrives" {
    type = "date"
    keys = ["arrivalTime"]
  }
  prop "description" {
    keys = ["description", "og:description", "twitter:description", "html:description", "DC.description"]
    long = true
  }
  prop "price" {
    type = "number"
    keys = ["offers.price"]
  }
  prop "currency" {
    keys = ["offers.priceCurrency"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "term" {
  description = "A word or subject with its definition, as in a dictionary or encyclopedia."
  standard = "schema:DefinedTerm"
  declared = true
  prop "name" {
    keys = ["name", "og:title", "twitter:title", "DC.title"]
    required = true
  }
  prop "definition" {
    keys = ["description"]
    required = true
    long = true
  }
  prop "code" {
    keys = ["termCode"]
  }
  prop "set" {
    keys = ["inDefinedTermSet.name"]
  }
  prop "url" {
    title = "URL"
    keys = ["url", "html:canonical", "og:url", "twitter:url"]
  }
}

type "web_page" {
  description = "Any web page that is nothing more special."
  standard = "html:page"
  declared = true
  prop "title" {
    required = true
  }
  prop "description" {
    keys = ["description"]
    long = true
  }
  prop "keywords" {
    keys = ["keywords", "article:tag"]
  }
  prop "author" {
    keys = ["author", "article:author", "DC.creator"]
  }
  prop "language" {
    keys = ["language"]
  }
  prop "url" {
    title = "URL"
  }
}
